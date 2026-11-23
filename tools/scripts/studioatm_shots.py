"""Scratch: Studio preview of the fog's "Most opaque" at 0.2 and 1.0 (STUDIO-ATM-FIX).

    python -I tools/scripts/studioatm_shots.py --exe MC_WORLD_STUDIO_EXE --out DIR
"""
import argparse
import os
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

BASE = "preset=swamp_mist;biome=Swampland;time=6000;select=swamp_mist;radius=5;fog_density=0.5;scale=1"
SCENES = {
    "fog-opacity-0.2": BASE + ";fog_opacity=0.2",
    "fog-opacity-1.0": BASE + ";fog_opacity=1.0",
}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--delay", type=float, default=25.0)
    ap.add_argument("--size", default="1600x900")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for name, spec in SCENES.items():
        png = out / f"{name}.png"
        png.unlink(missing_ok=True)
        env = dict(os.environ)
        env.update(MC_STUDIO_SHOT=str(png), MC_STUDIO_SHOT_DELAY=str(a.delay), MC_STUDIO_PAGE="atmosphere", MC_STUDIO_ATMOS=spec, MC_STUDIO_SIZE=a.size)
        t0 = time.time()
        p = bgproc.popen_background([a.exe], env=env)
        try:
            p.wait(timeout=240)
        except Exception:
            p.kill()
        print(f"{name}: {'ok' if png.exists() else 'NO PICTURE'} ({time.time() - t0:.0f}s) {png}")


if __name__ == "__main__":
    main()
