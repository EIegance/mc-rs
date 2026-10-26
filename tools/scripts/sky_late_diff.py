"""SOD-22's picture gate: `MC_GFX_DIFF=vk_sky_after_opaque:N:seed[:radius[:vertical]]` on sky scenes, with the Vulkan renderer.

    python -I tools/scripts/sky_late_diff.py [--exe EXE] [--n 300] [--seed 7] [--size WxH] [--emu-thread on|off] [--tier T] [VARIANT...]

Each variant is a copy of a scene with something changed, written to a temporary scene directory: the sunset sky (the sunrise glow and the sun), the
day sky, the night sky (moon and stars), rain, fast graphics, the End's sky box, under water, the clouds drawn before the terrain (SOD-22b, fancy and
fast, with each of those skies) and the Nether, where the sky keeps its old place (there is none). For each variant the client draws N random cameras round the scene's (any yaw and pitch) twice, with the sky before the
terrain and after it, compares the two frames byte for byte and exits (crates/client/src/main.rs `gfx_diff`). Ends with `SKY LATE DIFF OK n/n`
or `... FAILED ...`. A variant passes when every camera is identical and the sky was (or, for the old-place cases, was not) drawn after the terrain.
"""
import argparse
import os
import re
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

NOCLOUDS = ["opt.clouds=false"]
# name: (scene it copies, {key: value} changes, extra "opt." lines, expects the sky to be drawn after the terrain)
VARIANTS = {
    "sunset": ("vkd_sky", {}, NOCLOUDS, True),
    "day": ("vkd_clouds", {}, NOCLOUDS, True),
    "night": ("vkd_night", {}, NOCLOUDS, True),
    "rain": ("vkd_clouds", {"weather": "rain"}, NOCLOUDS, True),
    "fast": ("vkd_clouds", {}, [*NOCLOUDS, "opt.fancyGraphics=false"], True),
    "above": ("vkd_clouds", {"y": "140.0", "pitch": "20"}, [], True),
    "above_fast": ("vkd_clouds", {"y": "140.0", "pitch": "20"}, ["opt.fancyGraphics=false"], True),
    # (the saved plains world with the End's sky: `MC_SCENE_DIMENSION=1`; its clouds are never drawn)
    "end": ("vkd_clouds", {}, ["env.MC_SCENE_DIMENSION=1"], True),
    "water": ("view_water_up", {}, NOCLOUDS, True),
    # (SOD-22b: the clouds are drawn before the terrain, below y 128: their depth, the sky on the pixels they cover, their colour, the terrain,
    # the rest of the sky)
    "clouds": ("vkd_clouds", {}, [], True),
    "clouds_fast": ("vkd_clouds", {}, ["opt.fancyGraphics=false"], True),
    "c_sunset": ("vkd_sky", {}, [], True),
    "c_sunset_fast": ("vkd_sky", {}, ["opt.fancyGraphics=false"], True),
    "c_night": ("vkd_night", {}, [], True),
    "c_night_fast": ("vkd_night", {}, ["opt.fancyGraphics=false"], True),
    "c_rain": ("vkd_clouds", {"weather": "rain"}, [], True),
    "c_rain_fast": ("vkd_clouds", {"weather": "rain"}, ["opt.fancyGraphics=false"], True),
    # (the Nether has no sky)
    "nether": ("vkd_clouds", {}, ["env.MC_SCENE_DIMENSION=-1"], False),
}


def write_scenes(tmp, names, size):
    for name in names:
        base, changes, extra, _ = VARIANTS[name]
        lines = (s.ROOT / "tools" / "screens" / "scenes" / f"{base}.txt").read_text(encoding="utf-8").splitlines()
        keys = dict(changes)
        if size:
            keys.update(width=size[0], height=size[1])
        out = [l for l in lines if not re.match(r"\s*(" + "|".join(keys) + r")\s*=", l)] if keys else list(lines)
        if not any(re.match(r"\s*golden\s*=", l) for l in out):
            out.append(f"golden={base}")  # (the copy reads the capture of the scene it copies)
        out += [f"{k}={v}" for k, v in keys.items()] + extra
        (Path(tmp) / f"sl_{name}.txt").write_text("\n".join(out) + "\n", encoding="utf-8")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--n", type=int, default=300)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--radius", type=float, default=12.0)
    ap.add_argument("--size", default=None, help="WxH of the frames (the scene's own by default)")
    ap.add_argument("--tier", default=None, help="MC_GFX_VK_TIER (auto, baseline, modern)")
    ap.add_argument("--emu-thread", choices=["on", "off"], default=None, help="MC_EMU_THREAD for the run")
    ap.add_argument("--gpu-culling", choices=["on", "off"], default="off", help="the terrain's GPU culling; its draw order varies from frame to frame, which moves a pixel in cameras that see much terrain, with or without the option, so the gate has it off")
    ap.add_argument("--control", choices=["off", "on"], default=None, help="MC_EMU_SKY_LATE=0|1 for both frames of every camera: a control run that must find no difference by itself")
    ap.add_argument("variants", nargs="*", default=list(VARIANTS))
    a = ap.parse_args()
    os.environ["MC_GFX_RENDERER"] = "vulkan"
    os.environ["MC_NO_FOCUS"] = "1"
    os.environ["MC_GFX_GPU_CULLING"] = a.gpu_culling
    os.environ.pop("MC_EMU_SKY_LATE", None)
    if a.control:
        os.environ["MC_EMU_SKY_LATE"] = "1" if a.control == "on" else "0"
    if a.tier:
        os.environ["MC_GFX_VK_TIER"] = a.tier
    if a.emu_thread:
        os.environ["MC_EMU_THREAD"] = "1" if a.emu_thread == "on" else "0"
    size = a.size.split("x") if a.size else None
    bad = []
    with tempfile.TemporaryDirectory() as tmp:
        write_scenes(tmp, a.variants, size)
        screens.SCENES = Path(tmp)
        for name in a.variants:
            scene = f"sl_{name}"
            # (the cameras of "above" straddle the cloud layer's height 128 - no: they stay on one side, as the variant says)
            spec = f"vk_sky_after_opaque:{a.n}:{a.seed}:{a.radius}:{a.radius * 0.5 if name != 'above' and name != 'above_fast' else 4.0}"
            os.environ["MC_GFX_DIFF"] = spec
            try:
                screens.render_rust(scene, Path(a.exe))
            except SystemExit:
                pass  # (the client exits after the diff without a screenshot)
            log = (screens.RUN / scene / "rust.log").read_text(encoding="utf-8", errors="replace")
            m = re.findall(r"^\[gfx-diff\] vk_sky_after_opaque (\d+) cameras: (\d+) identical, (\d+) differ; (\d+) of (\d+) skies", log, re.M)
            if not m:
                print(f"{name:12} NO RESULT (see {screens.RUN / scene / 'rust.log'})")
                print(log[-2000:])
                bad.append(name)
                continue
            n, same, differ, late, _ = (int(v) for v in m[-1])
            expect = VARIANTS[name][3]
            ok = differ == 0 and same == n and ((late > 0) if expect else (late == 0))
            print(f"{name:12} {n} cameras: {same} identical, {differ} differ; {late} skies drawn after the terrain  {'ok' if ok else 'FAILED'}", flush=True)
            if not ok:
                for line in log.splitlines():
                    if line.startswith("[gfx-diff] camera"):
                        print("   ", line)
                bad.append(name)
    total = len(a.variants)
    if bad:
        print(f"SKY LATE DIFF FAILED {len(bad)} of {total}: {' '.join(bad)}")
        return 1
    print(f"SKY LATE DIFF OK {total}/{total}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
