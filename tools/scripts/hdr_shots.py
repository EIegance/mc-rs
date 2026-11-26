"""HDR's PC check (docs/extensions/hdr/PLAN.md): the SDR picture must not change, and on an HDR display the HDR swapchain must be made.

    python -I tools/scripts/hdr_shots.py [--exe EXE] [--scene SCENE] [--out DIR] [--only NAME,NAME]

Renders SCENE (default `shine_dark`: lava, glowstone and torches in the dark) with the Rust client, Vulkan, and writes `<out>/<scene>_<name>.png`
(default `U:/mcwt/reports/hdr`) for:
  - `off`      the default options, offscreen (the screenshot gate's path);
  - `win_off`  the window's swapchain (`MC_VK_WINDOW=1`), HDR off;
  - `win_on`   the window's swapchain, `hdr=on`: on an SDR display the renderer falls back (the picture is `win_off`'s); on an HDR display the frame
               is RGBA16F and the screenshot is its SDR look (8-bit clamp), which differs from `win_off` only where a light source is lifted.
Prints per picture the share of pixels that differ from the first one and the `[render-vk] HDR` lines of the client's log.
Exit 1 when `win_off` differs from `off` at all, or when `win_on` differs from `win_off` while the log says the output is SDR.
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
import shine_shots  # noqa: E402

# name -> environment
VARIANTS = {
    "off": {},
    "win_off": {"MC_VK_WINDOW": "1"},
    "win_on": {"MC_VK_WINDOW": "1", "MC_GFX_HDR": "on"},
}


def differing(a, b):
    w, h, A = screendiff.read_png(a)
    w2, h2, B = screendiff.read_png(b)
    if (w, h) != (w2, h2):
        return 1.0
    return sum(1 for i in range(0, w * h * 3, 3) if A[i:i + 3] != B[i:i + 3]) / float(w * h)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--scene", default="shine_dark")
    ap.add_argument("--out", default="U:/mcwt/reports/hdr")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    if a.scene == "shine_dark":
        shine_shots.ensure_world(a.scene)
    names = [n for n in a.only.split(",") if n] or list(VARIANTS)
    pics, hdr_lines = {}, {}
    for name in names:
        for k in [k for k in os.environ if k.startswith("MC_GFX_") or k == "MC_VK_WINDOW"]:
            del os.environ[k]
        os.environ["MC_GFX_RENDERER"] = "vulkan"
        os.environ.update(VARIANTS[name])
        screens.render_rust(a.scene, Path(a.exe))
        run = screens.RUN / a.scene
        dst = out / f"{a.scene}_{name}.png"
        shutil.copyfile(run / "rust.png", dst)
        log = (run / "rust.log").read_text(encoding="utf-8", errors="replace") if (run / "rust.log").exists() else ""
        hdr_lines[name] = [ln.strip() for ln in log.splitlines() if "[render-vk] HDR" in ln]
        pics[name] = dst
        first = pics[names[0]]
        share = "" if dst == first else f"  differs from {names[0]} in {100.0 * differing(first, dst):.3f} % of the pixels"
        print(f"{name:8} -> {dst}{share}", flush=True)
        for ln in hdr_lines[name]:
            print(f"         {ln}", flush=True)
    bad = []
    if "off" in pics and "win_off" in pics and differing(pics["off"], pics["win_off"]) > 0:
        bad.append("the window's picture differs from the offscreen one with HDR off")
    if "win_off" in pics and "win_on" in pics:
        sdr = any("lists no HDR colour space" in ln for ln in hdr_lines.get("win_on", []))
        if sdr and differing(pics["win_off"], pics["win_on"]) > 0:
            bad.append("HDR on fell back to SDR but the picture changed")
        if not hdr_lines.get("win_on"):
            bad.append("no [render-vk] HDR line in the HDR run's log")
    for b in bad:
        print("HDR CHECK FAILED:", b, flush=True)
    if not bad:
        print("HDR CHECK OK", flush=True)
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
