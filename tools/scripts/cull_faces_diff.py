"""The picture gate of `cull_faces` (CULL-FACES): screens scenes drawn with every face meshed and with the hidden faces left out, compared byte for byte.

    MC_SCREENS_EXE=EXE python -I tools/scripts/cull_faces_diff.py SCENE...
    MC_SCREENS_EXE=EXE python -I tools/scripts/cull_faces_diff.py --n 200 [--seed 7] [--radius R [--vradius V]] SCENE...   (random cameras, `MC_GFX_DIFF=cull_faces:N:seed`)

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


def random_cameras(scenes, n, seed, radius, vradius):
    import re
    spec = f"cull_faces:{n}:{seed}" + (f":{radius}" + (f":{vradius}" if vradius else "") if radius else "")
    os.environ["MC_GFX_DIFF"] = spec
    os.environ["MC_NO_FOCUS"] = "1"
    exe = Path(os.environ["MC_SCREENS_EXE"]) if os.environ.get("MC_SCREENS_EXE") else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    bad = []
    for name in scenes:
        try:
            screens.render_rust(name, exe)
        except SystemExit:
            pass  # (the client exits after the diff without a screenshot)
        log = (screens.RUN / name / "rust.log").read_text(encoding="utf-8", errors="replace")
        m = re.findall(r"^\[gfx-diff\] cull_faces (\d+) cameras: (\d+) identical, (\d+) differ$", log, re.M)
        if not m:
            print(f"{name:16} NO RESULT (see {screens.RUN / name / 'rust.log'})")
            bad.append(name)
            continue
        cams, same, differ = (int(v) for v in m[-1])
        print(f"{name:16} {cams} cameras: {same} identical, {differ} differ  {'ok' if differ == 0 else 'FAILED'}", flush=True)
        if differ:
            bad.append(name)
    print(f"CULL FACES RANDOM DIFF {'FAILED ' + str(len(bad)) + ' of ' + str(len(scenes)) if bad else 'OK ' + str(len(scenes)) + '/' + str(len(scenes))}")
    return 1 if bad else 0


def main():
    args = sys.argv[1:]
    n, seed, radius, vradius = 0, 7, None, None
    while args and args[0] in ("--n", "--seed", "--radius", "--vradius"):
        v = args[1]
        if args[0] == "--n":
            n = int(v)
        elif args[0] == "--seed":
            seed = int(v)
        elif args[0] == "--radius":
            radius = v
        else:
            vradius = v
        args = args[2:]
    scenes = args
    if not scenes:
        print("usage: cull_faces_diff.py [--n N] SCENE...")
        return 2
    if n:
        return random_cameras(scenes, n, seed, radius, vradius)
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
