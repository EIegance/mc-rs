"""The fog crossroads pictures (slice VK-FOG, docs/CLIENT_PERF_VULKAN.md section 4): one scene, the vanilla fog and every preset / sample curve.

    python -I tools/scripts/vk_fog_shots.py [--exe EXE] [--scene SCENE] [--out DIR] [--validation] [--only NAME,NAME]

Renders SCENE (default `fog_landscape`: an open landscape at view distance 16) with the Rust client and writes `<out>/<name>.png` (default
`docs/reports/vk-choices/fog`) for: `vanilla_gl` (the GL renderer, the reference), `vanilla` (Vulkan, the default options), the presets
`off`, `0.8`, `0.6`, `0.4`, `0.2` (`fog_mode=preset`, `fog_start=..`) and two sample curves, `curve_soft` and `curve_thick_edge`
(`fog_mode=curve`). The options go in as `MC_GFX_*` variables, which win over any options file. With `--validation` the Khronos layer runs and
every Vulkan render must report 0 errors and 0 warnings. Also prints, per picture, the share of pixels that differ from `vanilla`.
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

CURVE_SOFT = "0:0,0.5:0.15,1:0.7"
CURVE_THICK_EDGE = "0:0,0.6:0.05,0.85:0.5,1:1"

# name -> (renderer, MC_GFX_* options)
VARIANTS = {
    "vanilla_gl": ("gl", {}),
    "vanilla": ("vulkan", {}),
    "off": ("vulkan", {"FOG_MODE": "preset", "FOG_START": "off"}),
    "0.8": ("vulkan", {"FOG_MODE": "preset", "FOG_START": "0.8"}),
    "0.6": ("vulkan", {"FOG_MODE": "preset", "FOG_START": "0.6"}),
    "0.4": ("vulkan", {"FOG_MODE": "preset", "FOG_START": "0.4"}),
    "0.2": ("vulkan", {"FOG_MODE": "preset", "FOG_START": "0.2"}),
    "curve_soft": ("vulkan", {"FOG_MODE": "curve", "FOG_CURVE": CURVE_SOFT}),
    "curve_thick_edge": ("vulkan", {"FOG_MODE": "curve", "FOG_CURVE": CURVE_THICK_EDGE}),
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--scene", default="fog_landscape")
    ap.add_argument("--out", default=str(s.ROOT / "docs" / "reports" / "vk-choices" / "fog"))
    ap.add_argument("--validation", action="store_true")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    names = [n for n in a.only.split(",") if n] or list(VARIANTS)
    base = None
    bad = False
    for name in names:
        renderer, opts = VARIANTS[name]
        for k in [k for k in os.environ if k.startswith("MC_GFX_")]:
            del os.environ[k]
        os.environ["MC_GFX_RENDERER"] = renderer
        for k, v in opts.items():
            os.environ["MC_GFX_" + k] = v
        if a.validation and renderer == "vulkan":
            os.environ["MC_VK_VALIDATION"] = "1"
        else:
            os.environ.pop("MC_VK_VALIDATION", None)
        screens.render_rust(a.scene, Path(a.exe))
        run = screens.RUN / a.scene
        dst = out / f"{name}.png"
        shutil.copyfile(run / "rust.png", dst)
        log = (run / "rust.log").read_text(encoding="utf-8", errors="replace")
        note = ""
        if a.validation and renderer == "vulkan":
            m = re.findall(r"\[render-vk\] validation: (\d+) errors, (\d+) warnings", log)
            if not m or m[-1] != ("0", "0"):
                bad = True
            note = f" validation {m[-1][0]}/{m[-1][1]}" if m else " validation: no line"
        if name == "vanilla":
            base = dst
        share = ""
        if base is not None and name != "vanilla":
            w, h, A = screendiff.read_png(base)
            _, _, B = screendiff.read_png(dst)
            diff = sum(1 for i in range(0, w * h * 3, 3) if A[i:i + 3] != B[i:i + 3])
            share = f"  differs from vanilla in {100.0 * diff / (w * h):.2f} % of the pixels"
        print(f"{name:18} -> {dst}{note}{share}", flush=True)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
