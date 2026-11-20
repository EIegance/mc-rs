"""gpucost_diff.py - the picture gate of GPU-COST-1's vignette skip: the same exe draws screens scenes twice, `MC_CP3_OFF=vigskip` (the quad drawn as before) and default (skipped
while its blend changes no pixel), and the two PNGs are compared pixel by pixel.

    python -I tools/scripts/gpucost_diff.py --exe EXE [--scenes gui_hud_1280,gui_f3,forest,...] [--size 1280x720]

Prints per scene: pixels that differ, pixels, max channel difference. Pinned scenes (`vignette=` key: brightness 0 at the start of the frame) are the ones where the skip acts.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import bgproc  # noqa: E402
import rd80_mem_ab  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402


def shot(name, exe, size, off, out_dir, tag=None, switch="vigskip"):
    path, keys, opts = screens.load_scene(name)
    gold = screens.gold_dir(name)
    tag = tag or ("A" if off else "B")
    game = out_dir / f"game-{name}-{tag}"
    shutil.rmtree(game, ignore_errors=True)
    screens.write_options(game, opts)
    shutil.copytree(gold / "world", game / "saves" / keys.get("save", "scene"))
    shutil.copy(gold / "chunks.txt", game / "chunks.txt")
    out = out_dir / f"{name}-{tag}.png"
    out.unlink(missing_ok=True)
    w, h = size
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--scene", str(path), "--screenshot", str(out), "--frames", "240", "--width", str(w), "--height", str(h)]
    env = {**os.environ, "MC_NO_FOCUS": "1", "MC_SCENE_FBO": "1", "MC_GFX_RENDERER": "vulkan"}
    env.update({k[4:]: v for k, v in keys.items() if k.startswith("env.")})
    env.pop("MC_CP3_OFF", None)
    if off:
        env["MC_CP3_OFF"] = switch
    bgproc.run_background(cmd, cwd=game, env=env, timeout=900, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    shutil.rmtree(game, ignore_errors=True)
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--scenes", default="gui_hud_1280,gui_f3,gui_chat,anim_hud,forest,plains,ents_night")
    ap.add_argument("--size", default="1280x720")
    ap.add_argument("--switch", default="vigskip", help="the MC_CP3_OFF switch of side A (vigskip, twinskip, ...)")
    ap.add_argument("--noise", action="store_true", help="both pictures with the skip off: the run-to-run noise floor of the scene")
    ap.add_argument("--out", default="D:/mc-offload/scratch/agent-af48934f113f30dd2/diff")
    a = ap.parse_args()
    size = tuple(int(v) for v in a.size.split("x"))
    out_dir = Path(a.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    bad = 0
    for name in a.scenes.split(","):
        pa = shot(name, a.exe, size, True, out_dir, switch=a.switch)
        pb = shot(name, a.exe, size, a.noise, out_dir, "B", switch=a.switch)
        if not (pa.exists() and pb.exists()):
            print(f"{name}: no picture")
            bad += 1
            continue
        d = rd80_mem_ab.png_diff(pa, pb)
        bad += d[0] != 0
        print(f"{name}: differ {d[0]} of {d[1]} px, max channel diff {d[2]}", flush=True)
    print("DIFF OK" if not bad else f"DIFF: {bad} scene(s) differ")


if __name__ == "__main__":
    bgproc.mark_bench()
    main()
