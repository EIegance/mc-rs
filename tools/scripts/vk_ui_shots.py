"""The pictures of the in-game Rust graphics screens (slice VK-UI, docs/CLIENT_PERF_VULKAN.md section 4).

    python -I tools/scripts/vk_ui_shots.py [--exe EXE] [--vulkan-exe EXE] [--out DIR] [--only NAME,NAME]

Renders the Rust-only scenes `vkui_*` (tools/screens/scenes: the saved world of `explore` with a screen open over it and the mouse pinned on a button,
so the hover text shows) and writes `<out>/<name>.png` (default `docs/reports/vk-choices/vk-ui`):

  video, video_rd, video_fps   Options > Video Settings: "Rust Graphics..." bottom right, the render distance slider, the frame rate slider where Advanced OpenGL was; video_vk: the render distance slider with Vulkan
  hub, renderer, performance, particles, details, lighting, textures, fog   the sub-screens, GL renderer (the Vulkan-only rows greyed)
  *_vk                  the same with the Vulkan renderer (`--vulkan-exe`, a client built with `--features vulkan`): nothing greyed
  curve_gl, curve_vk    the fog curve editor with a sample curve; with Vulkan the world behind is drawn with that curve's fog

The options go in as `MC_GFX_*` variables. Prints the path of each picture.
"""
import argparse
import os
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

SAMPLE_CURVE = "0:0,0.25:0,0.6:0.35,0.85:0.8,1:1"

# name -> (scene, renderer, MC_GFX_* options)
GL = ("gl", {})
VK = ("vulkan", {})
CURVE = {"FOG_MODE": "curve", "FOG_CURVE": SAMPLE_CURVE}
VARIANTS = {
    "video": ("vkui_video", *GL),
    "hub": ("vkui_hub", *GL),
    "renderer": ("vkui_renderer", *GL),
    "renderer_vk": ("vkui_renderer", "vulkan", {}),
    "performance": ("vkui_performance", *GL),
    "particles": ("vkui_particles", *GL),
    "details": ("vkui_details", *GL),
    "lighting": ("vkui_lighting", *GL),
    "textures": ("vkui_textures", *GL),
    "fog": ("vkui_fog", *GL),
    "fog_vk": ("vkui_fog", "vulkan", {}),
    "video_rd": ("vkui_video_rd", *GL),
    "video_fps": ("vkui_video_fps", *GL),
    "video_vk": ("vkui_video_rd", "vulkan", {"RENDER_DISTANCE": "24"}),
    "curve_gl": ("vkui_curve", "gl", CURVE),
    "curve_vk": ("vkui_curve", "vulkan", CURVE),
}


def main():
    ap = argparse.ArgumentParser()
    exe = s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    ap.add_argument("--exe", default=str(exe))
    ap.add_argument("--vulkan-exe", default="")
    ap.add_argument("--out", default=str(s.ROOT / "docs" / "reports" / "vk-choices" / "vk-ui"))
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    names = [n for n in a.only.split(",") if n] or [n for n, v in VARIANTS.items() if v[1] == "gl" or a.vulkan_exe]
    for name in names:
        scene, renderer, opts = VARIANTS[name]
        for k in [k for k in os.environ if k.startswith("MC_GFX_")]:
            del os.environ[k]
        os.environ["MC_GFX_RENDERER"] = renderer
        for k, v in opts.items():
            os.environ["MC_GFX_" + k] = v
        screens.render_rust(scene, Path(a.vulkan_exe if renderer == "vulkan" else a.exe))
        dst = out / f"{name}.png"
        shutil.copyfile(screens.RUN / scene / "rust.png", dst)
        print(f"{name:14} -> {dst}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
