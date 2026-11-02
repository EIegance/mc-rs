"""The picture gate of `vk_gpu_occlusion`: screens scenes drawn by the Vulkan renderer with the occlusion culling off and forced on (`always`: every opaque pass,
whatever it hides), compared byte for byte.

    python -I tools/scripts/occlusion_diff.py [--rd 12,16,24,32] SCENE...

It runs `screens.py rust` (which builds the client with `MCR_CLIENT_FEATURES`, default `perf-layer,vulkan`) twice per render distance with
`MC_GFX_RENDERER=vulkan`, `MC_GFX_RENDER_DISTANCE=<rd>` and `MC_VK_TERRAIN_OCCLUSION=0` / `always`, keeps the two pictures under run/screens/<scene>/occ-*.png and
compares the pixels. Ends with `OCCLUSION DIFF OK n/n` or `OCCLUSION DIFF FAILED ...`.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402


def render(scenes, env_extra):
    env = {**os.environ, "MCR_CLIENT_FEATURES": os.environ.get("MCR_CLIENT_FEATURES", "perf-layer,vulkan"), "MC_GFX_RENDERER": "vulkan", **env_extra}
    subprocess.run([sys.executable, "-I", str(HERE / "screens.py"), "rust", *scenes], cwd=s.ROOT, env=env, check=True)


def pixels(path):
    w, h, rgb = screendiff.read_png(path)
    return (w, h), bytes(rgb)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rd", default="16")
    ap.add_argument("--on", default="always", help="the second setting (0 = the noise floor: off against off)")
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    bad, total = [], 0
    for rd in a.rd.split(","):
        shots = {}
        for label, value in (("off", "0"), ("on", a.on)):
            render(a.scenes, {"MC_GFX_RENDER_DISTANCE": rd, "MC_VK_TERRAIN_OCCLUSION": value})
            for n in a.scenes:
                dst = screens.RUN / n / f"occ-rd{rd}-{label}.png"
                shutil.copy(screens.RUN / n / "rust.png", dst)
                shots[(n, label)] = dst
        for n in a.scenes:
            total += 1
            (sa, pa), (sb, pb) = pixels(shots[(n, "off")]), pixels(shots[(n, "on")])
            differ = sum(1 for i in range(0, len(pa), 3) if pa[i:i + 3] != pb[i:i + 3]) if sa == sb else -1
            print(f"{n} RD {rd}: {'identical' if differ == 0 else f'{differ} pixels differ'}", flush=True)
            if differ != 0:
                bad.append(f"{n}@{rd}")
                w = sa[0]
                at = [i // 3 for i in range(0, len(pa), 3) if pa[i:i + 3] != pb[i:i + 3]][:6]
                print("  first differing pixels (x, y, off, on):", [(p % w, p // w, tuple(pa[p * 3:p * 3 + 3]), tuple(pb[p * 3:p * 3 + 3])) for p in at])
    if bad:
        print(f"OCCLUSION DIFF FAILED {len(bad)} of {total}: {' '.join(bad)}")
        return 1
    print(f"OCCLUSION DIFF OK {total}/{total}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
