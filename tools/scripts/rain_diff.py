"""PERF-RAIN's picture gate: `MC_GFX_DIFF=vk_early_alpha:N:seed[:radius[:vertical]]` on rain, snow and mixed scenes, with the Vulkan renderer.

    python -I tools/scripts/rain_diff.py [--exe EXE] [--n 300] [--seed 7] [--size WxH] [--emu-thread on|off] [--tier T] [VARIANT...]

Each variant is a copy of a scene with something changed, written to a temporary scene directory: rain (the oracle's `rain` world), snow (a taiga,
`perf_rain_snow`, rain on a saved world through `MC_SCENE_RAIN`), the mixed coast where the taiga's snow meets the ocean's rain (cameras up to 60 blocks
away), fast graphics, night, a weaker weather (`weather_opacity` 50), and scenes without weather but full of alpha-tested draws (mobs, a village, trees).
For each variant the client draws N random cameras round the scene's (any yaw and pitch) twice, with the alpha test after the lightmap lookup and
before it, compares the two frames byte for byte and exits (crates/client/src/main.rs `gfx_diff`). Ends with `RAIN DIFF OK n/n` or `... FAILED ...`.
A variant passes when every camera is identical and draws carried the early test.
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

# name: (scene it copies, {key: value} changes, extra lines, camera radius in blocks)
VARIANTS = {
    "rain": ("rain", {}, [], 12.0),
    "rain_far": ("rain", {}, [], 40.0),
    "rain_fast": ("rain", {}, ["opt.fancyGraphics=false"], 12.0),
    "rain_night": ("rain", {"time": "18000"}, [], 12.0),
    "rain_50": ("rain", {}, ["env.MC_GFX_WEATHER_OPACITY=50"], 12.0),
    "snow": ("perf_rain_snow", {}, [], 12.0),
    "snow_low": ("perf_rain_snow", {"y": "70.0", "pitch": "0"}, [], 12.0),
    "mixed": ("perf_rain_snow", {}, [], 60.0),
    "snow_fast": ("perf_rain_snow", {}, ["opt.fancyGraphics=false"], 12.0),
    "snow_night": ("perf_rain_snow", {"time": "18000"}, [], 12.0),
    # (no weather: the early test applies to every alpha-tested draw of the emulator, not only the weather's)
    "mobs": ("n1_mobs", {}, [], 12.0),
    "village": ("sg_village", {}, [], 12.0),
    "trees": ("aa_trees", {}, [], 12.0),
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
        if not any(re.match(r"\s*rustonly\s*=", l) for l in out):
            out.append("rustonly=1")
        (Path(tmp) / f"rd_{name}.txt").write_text("\n".join(out) + "\n", encoding="utf-8")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--n", type=int, default=300)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--size", default=None, help="WxH of the frames (the scene's own by default)")
    ap.add_argument("--tier", default=None, help="MC_GFX_VK_TIER (auto, baseline, modern)")
    ap.add_argument("--emu-thread", choices=["on", "off"], default=None, help="MC_EMU_THREAD for the run")
    ap.add_argument("--gpu-culling", choices=["on", "off"], default="off", help="the terrain's GPU culling; its draw order varies from frame to frame, which moves a pixel in cameras that see much terrain, with or without the option, so the gate has it off")
    ap.add_argument("--control", choices=["off", "on"], default=None, help="MC_EMU_EARLY_ALPHA=0|1 for both frames of every camera: a control run that must find no difference by itself")
    ap.add_argument("variants", nargs="*", default=list(VARIANTS))
    a = ap.parse_args()
    os.environ["MC_GFX_RENDERER"] = "vulkan"
    os.environ["MC_NO_FOCUS"] = "1"
    os.environ["MC_GFX_GPU_CULLING"] = a.gpu_culling
    os.environ.pop("MC_EMU_EARLY_ALPHA", None)
    if a.control:
        os.environ["MC_EMU_EARLY_ALPHA"] = "1" if a.control == "on" else "0"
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
            scene = f"rd_{name}"
            radius = VARIANTS[name][3]
            os.environ["MC_GFX_DIFF"] = f"vk_early_alpha:{a.n}:{a.seed}:{radius}:{radius * 0.5}"
            try:
                screens.render_rust(scene, Path(a.exe))
            except SystemExit:
                pass  # (the client exits after the diff without a screenshot)
            log = (screens.RUN / scene / "rust.log").read_text(encoding="utf-8", errors="replace")
            m = re.findall(r"^\[gfx-diff\] vk_early_alpha (\d+) cameras: (\d+) identical, (\d+) differ; (\d+) of (\d+) draws", log, re.M)
            if not m:
                print(f"{name:12} NO RESULT (see {screens.RUN / scene / 'rust.log'})")
                print(log[-2000:])
                bad.append(name)
                continue
            n, same, differ, drawn, _ = (int(v) for v in m[-1])
            ok = differ == 0 and same == n and drawn > 0
            print(f"{name:12} {n} cameras: {same} identical, {differ} differ; {drawn} draws with the early test  {'ok' if ok else 'FAILED'}", flush=True)
            if not ok:
                for line in log.splitlines():
                    if line.startswith("[gfx-diff] camera"):
                        print("   ", line)
                bad.append(name)
    total = len(a.variants)
    if bad:
        print(f"RAIN DIFF FAILED {len(bad)} of {total}: {' '.join(bad)}")
        return 1
    print(f"RAIN DIFF OK {total}/{total}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
