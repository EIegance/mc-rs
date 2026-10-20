"""The mipmap / anisotropic filtering crossroads pictures (slice F5, docs/CLIENT_PERF_VULKAN.md section 4): the same scenes with the terrain atlas
without mip levels (vanilla), with 2 and 4 levels, each without and with 16x anisotropic filtering.

    python -I tools/scripts/vk_mip_shots.py [--exe EXE] [--out DIR] [--scenes mip_far,mip_close] [--validation] [--only NAME,NAME]

Renders each scene with the Rust client and writes `<out>/<scene>_<variant>.png` (default `docs/reports/vk-choices/f5-mipmaps`) for the variants
`gl` (the GL renderer, the reference), `off` (Vulkan, default options: the vanilla look), `l2`, `l2_af16`, `l4`, `l4_af16` (`mipmap_levels` and
`anisotropic`). The options go in as `MC_GFX_*` variables. With `--validation` the Khronos layer runs and every Vulkan render must report 0 errors
and 0 warnings. Prints per picture the share of pixels that differ from `off`; `--check-default` also renders `off` once more with the options
set to their default values spelled out and requires the two pictures to be byte-identical (a stand-in for "default off = main's frames").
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
    "l2": ("vulkan", {"MIPMAP_LEVELS": "2"}),
    "l2_af16": ("vulkan", {"MIPMAP_LEVELS": "2", "ANISOTROPIC": "16"}),
    "l4": ("vulkan", {"MIPMAP_LEVELS": "4"}),
    "l4_af16": ("vulkan", {"MIPMAP_LEVELS": "4", "ANISOTROPIC": "16"}),
}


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


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--scenes", default="mip_far,mip_close")
    ap.add_argument("--out", default=str(s.ROOT / "docs" / "reports" / "vk-choices" / "f5-mipmaps"))
    ap.add_argument("--validation", action="store_true")
    ap.add_argument("--only", default="")
    ap.add_argument("--check-default", action="store_true")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    names = [n for n in a.only.split(",") if n] or list(VARIANTS)
    bad = False
    for scene in [x for x in a.scenes.split(",") if x]:
        base = None
        if a.check_default:
            names_run = ["off", "off_explicit", *[n for n in names if n != "off"]]
        else:
            names_run = names
        for name in names_run:
            if name == "off_explicit":
                renderer, opts = "vulkan", {"MIPMAP_LEVELS": "0", "ANISOTROPIC": "off"}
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
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
