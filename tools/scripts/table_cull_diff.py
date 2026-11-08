"""The picture gate of `vk_table_cull` (GP-4 T-1): screens scenes drawn by the Vulkan renderer with the opaque terrain culled from the game's list and from the
section table, compared byte for byte.

    MC_SCREENS_EXE=EXE python -I tools/scripts/table_cull_diff.py [--rd 16,32] [--occ 0,always] SCENE...

It runs `screens.py rust` twice per render distance and occlusion mode (`MC_VK_TERRAIN_OCCLUSION`: `0` = off, `always` = every opaque pass) with `MC_GFX_RENDERER=vulkan`,
`MC_GFX_RENDER_DISTANCE=<rd>`, `MC_VK_TERRAIN_GPU=1` (the GPU culling the table culling needs) and `MC_VK_TERRAIN_TABLE_CULL=0` / `1`, keeps the two pictures under
run/screens/<scene>/tc-*.png and compares the pixels. `--floor` compares the list path against itself instead (the noise floor of the GPU culling's atomic order). Ends
with `TABLE CULL DIFF OK n/n` or `TABLE CULL DIFF FAILED ...`. The client is the one of MC_SCREENS_EXE (a cross build) or the built one (`screens.py`).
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
    env = {**os.environ, "MCR_CLIENT_FEATURES": os.environ.get("MCR_CLIENT_FEATURES", "perf-layer,vulkan"), "MC_GFX_RENDERER": "vulkan", "MC_VK_TERRAIN_GPU": "1", **env_extra}
    subprocess.run([sys.executable, "-I", str(HERE / "screens.py"), "rust", *scenes], cwd=s.ROOT, env=env, check=True)


def pixels(path):
    w, h, rgb = screendiff.read_png(path)
    return (w, h), bytes(rgb)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rd", default="16")
    ap.add_argument("--occ", default="0,always")
    ap.add_argument("--floor", action="store_true", help="table culling off against off (the noise floor)")
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    bad, total = [], 0
    for rd in a.rd.split(","):
        for occ in a.occ.split(","):
            shots = {}
            for label, value in (("list", "0"), ("table", "0" if a.floor else "1")):
                render(a.scenes, {"MC_GFX_RENDER_DISTANCE": rd, "MC_VK_TERRAIN_OCCLUSION": occ, "MC_VK_TERRAIN_TABLE_CULL": value})
                for n in a.scenes:
                    dst = screens.RUN / n / f"tc-rd{rd}-occ{occ}-{label}.png"
                    shutil.copy(screens.RUN / n / "rust.png", dst)
                    shots[(n, label)] = dst
            for n in a.scenes:
                total += 1
                (sa, pa), (sb, pb) = pixels(shots[(n, "list")]), pixels(shots[(n, "table")])
                differ = sum(1 for i in range(0, len(pa), 3) if pa[i:i + 3] != pb[i:i + 3]) if sa == sb else -1
                print(f"{n} RD {rd} occlusion {occ}: {'identical' if differ == 0 else f'{differ} pixels differ'}", flush=True)
                if differ != 0:
                    bad.append(f"{n}@{rd}/{occ}")
                    w = sa[0]
                    at = [i // 3 for i in range(0, len(pa), 3) if pa[i:i + 3] != pb[i:i + 3]][:6]
                    print("  first differing pixels (x, y, list, table):", [(p % w, p // w, tuple(pa[p * 3:p * 3 + 3]), tuple(pb[p * 3:p * 3 + 3])) for p in at])
    if bad:
        print(f"TABLE CULL DIFF FAILED {len(bad)} of {total}: {' '.join(bad)}")
        return 1
    print(f"TABLE CULL DIFF OK {total}/{total}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
