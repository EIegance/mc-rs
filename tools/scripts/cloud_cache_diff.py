"""SOD-20's picture gate: `MC_GFX_DIFF=vk_cached_clouds:N:seed[:radius[:vertical]]` on cloud and sky scenes, with the Vulkan renderer.

    python -I tools/scripts/cloud_cache_diff.py [--exe EXE] [--n 600] [--seed 7] [--size WxH] [--emu-thread on|off] [--tier T] [VARIANT...]

Each variant is a copy of a scene (the saved plains / sunset worlds, looking up at the clouds) with something changed, written to a temporary scene
directory: the camera below the clouds, inside the 10 blocks where only one of the faces (underside, top) is drawn, above them, fast graphics (the
cache does not apply: both runs draw the one small batch), rain (a darker cloud colour), night, and the sunset sky. For each variant the Rust client
draws N random cameras round the scene's (any yaw and pitch, the position moved by up to `radius` blocks) at a random time of the first million ticks
(the scroll follows the time, so the cell the scroll lies in changes from camera to camera), once with the clouds built as the tesselator batch of the
original every frame and once from the cached mesh with the scroll added in the vertex shader, compares the two frames byte for byte and exits
(crates/client/src/main.rs `gfx_diff`). Prints the client's summary line per variant and ends with `CLOUD CACHE DIFF OK n/n` or `... FAILED ...`.
A variant passes when every camera is identical and the cache really drew clouds (`fast`: it does not apply, nothing is drawn from it).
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

# name: (scene it copies, {key: value} changes, extra "opt." lines, expects the cache to draw)
VARIANTS = {
    "low": ("vkd_clouds", {}, [], True),
    "both": ("vkd_clouds", {"y": "125.0", "pitch": "-20"}, [], True),
    "high": ("vkd_clouds", {"y": "137.0", "pitch": "20"}, [], True),
    "edge": ("vkd_clouds", {"y": "133.3", "pitch": "0"}, [], True),
    "fast": ("vkd_clouds", {}, ["opt.fancyGraphics=false"], False),
    "rain": ("vkd_clouds", {"weather": "rain"}, [], True),
    "night": ("vkd_clouds", {"time": "18000"}, [], True),
    "sunset": ("vkd_sky", {}, [], True),
}
# the vertical radius of a variant's cameras (blocks): the ones near a face switch straddle it
VRADIUS = {"both": 14.0, "high": 16.0, "edge": 8.0}


def write_scenes(tmp, names, size):
    for name in names:
        base, changes, extra, _ = VARIANTS[name]
        lines = (s.ROOT / "tools" / "screens" / "scenes" / f"{base}.txt").read_text(encoding="utf-8").splitlines()
        keys = dict(changes)
        if size:
            keys.update(width=size[0], height=size[1])
        out = [l for l in lines if not re.match(r"\s*(" + "|".join(keys) + r")\s*=", l)]
        out += [f"{k}={v}" for k, v in keys.items()] + extra
        (Path(tmp) / f"cc_{name}.txt").write_text("\n".join(out) + "\n", encoding="utf-8")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--n", type=int, default=600)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--radius", type=float, default=12.0)
    ap.add_argument("--size", default=None, help="WxH of the frames (the scene's own by default)")
    ap.add_argument("--tier", default=None, help="MC_GFX_VK_TIER (auto, baseline, modern)")
    ap.add_argument("--emu-thread", choices=["on", "off"], default=None, help="MC_EMU_THREAD for the run")
    ap.add_argument("--gpu-culling", choices=["on", "off"], default="off", help="the terrain's GPU culling; its draw order varies from frame to frame (atomic appends), which moves a pixel in cameras that see much terrain, with or without the cache, so the gate has it off")
    ap.add_argument("--control", choices=["off", "on"], default=None, help="MC_EMU_CLOUD_CACHE=0|1 for both frames of every camera: a control run that must find no difference by itself")
    ap.add_argument("variants", nargs="*", default=list(VARIANTS))
    a = ap.parse_args()
    os.environ["MC_GFX_RENDERER"] = "vulkan"
    os.environ["MC_NO_FOCUS"] = "1"
    os.environ["MC_GFX_GPU_CULLING"] = a.gpu_culling
    os.environ.pop("MC_EMU_CLOUD_CACHE", None)
    if a.control:
        os.environ["MC_EMU_CLOUD_CACHE"] = "1" if a.control == "on" else "0"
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
            scene = f"cc_{name}"
            spec = f"vk_cached_clouds:{a.n}:{a.seed}:{a.radius}:{VRADIUS.get(name, a.radius * 0.5)}"
            os.environ["MC_GFX_DIFF"] = spec
            try:
                screens.render_rust(scene, Path(a.exe))
            except SystemExit:
                pass  # (the client exits after the diff without a screenshot)
            log = (screens.RUN / scene / "rust.log").read_text(encoding="utf-8", errors="replace")
            m = re.findall(r"^\[gfx-diff\] vk_cached_clouds (\d+) cameras: (\d+) identical, (\d+) differ; (\d+) of (\d+) cloud passes", log, re.M)
            if not m:
                print(f"{name:8} NO RESULT (see {screens.RUN / scene / 'rust.log'})")
                print(log[-2000:])
                bad.append(name)
                continue
            n, same, differ, native, passes = (int(v) for v in m[-1])
            expect = VARIANTS[name][3]
            ok = differ == 0 and same == n and ((native > 0) if expect else (native == 0))
            print(f"{name:8} {n} cameras: {same} identical, {differ} differ; {native} of {passes} cloud passes from the cached mesh  {'ok' if ok else 'FAILED'}", flush=True)
            if not ok:
                for line in log.splitlines():
                    if line.startswith("[gfx-diff] camera"):
                        print("   ", line)
                bad.append(name)
    total = len(a.variants)
    if bad:
        print(f"CLOUD CACHE DIFF FAILED {len(bad)} of {total}: {' '.join(bad)}")
        return 1
    print(f"CLOUD CACHE DIFF OK {total}/{total}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
