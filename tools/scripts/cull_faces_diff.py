"""The picture gate of `cull_faces` (CULL-FACES): screens scenes drawn with every face meshed and with the hidden faces left out, compared byte for byte.

    MC_SCREENS_EXE=EXE python -I tools/scripts/cull_faces_diff.py SCENE...

It runs `screens.py rust` twice (`MC_GFX_CULL_FACES=0` / `1`), keeps the two pictures under run/screens/<scene>/cf-off.png and cf-on.png and compares the pixels.
Ends with `CULL FACES DIFF OK n/n` or `CULL FACES DIFF FAILED ...`. The client is the one of MC_SCREENS_EXE (a cross build) or the built one (`screens.py`).
"""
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


def render(scenes, value):
    env = {**os.environ, "MC_GFX_CULL_FACES": value}
    subprocess.run([sys.executable, "-I", str(HERE / "screens.py"), "rust", *scenes], cwd=s.ROOT, env=env, check=True)


def main():
    scenes = sys.argv[1:]
    if not scenes:
        print("usage: cull_faces_diff.py SCENE...")
        return 2
    for label, value in (("off", "0"), ("on", "1")):
        render(scenes, value)
        for n in scenes:
            shutil.copy(screens.RUN / n / "rust.png", screens.RUN / n / f"cf-{label}.png")
    bad = []
    for n in scenes:
        wa, ha, pa = screendiff.read_png(screens.RUN / n / "cf-off.png")
        wb, hb, pb = screendiff.read_png(screens.RUN / n / "cf-on.png")
        same = (wa, ha) == (wb, hb) and bytes(pa) == bytes(pb)
        print(f"{n}: {'identical' if same else 'DIFFERENT'}", flush=True)
        if not same:
            bad.append(n)
    if bad:
        print(f"CULL FACES DIFF FAILED {len(bad)} of {len(scenes)}: {' '.join(bad)}")
        return 1
    print(f"CULL FACES DIFF OK {len(scenes)}/{len(scenes)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
