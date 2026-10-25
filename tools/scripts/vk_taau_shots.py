"""The TAAU look study (AA-2, docs/decisions/pending/aa-2-taau.md): frame sequences of a scene with the Vulkan renderer at render scale 50 / 75 % with the
bilinear upscaler and with TAAU, beside the native picture (100 %, no upscaler), still and panning, with a rigid mover for the ghost test.

    python -I tools/scripts/vk_taau_shots.py [--exe EXE] [--out DIR] [--scenes xlow_taau_trees,xlow_taau_mobs,xlow_taau_water] [--scales 50,75]
        [--motions still,pan,move] [--frames 64] [--crop NAME:SCENE:x0,y0,x1,y1 ...] [--zoom 4] [--sharpness 70] [--validation]

For every scene, scale and motion it runs the client with `MC_ANIM_RUN=<frames>` and `MC_ANIM_DUMP` (every frame as a PNG) for the variants `ref` (100 %),
`bilinear`, `taau` and writes `<out>/<scene>/<motion>_<scale>/<variant>/frame_NNN.png`, the last frames of the three side by side
(`<scene>_<motion>_<scale>.png`) and the crops enlarged (`<scene>_<motion>_<scale>_<crop>.png`). It prints the root mean square difference of the last frame
from the native one, and for a still run the frame-to-frame change of the last frames (flicker). `--validation` runs the Khronos layer and requires 0 errors / 0 warnings.
The default output is `.gib/new-screens/taau` (not in git).

Motions: `still` (the camera does not move: the history converges), `pan` (`MC_SCENE_PAN`, 0.5 degrees a frame), `move` (`MC_SCENE_MOVE`: the scene's entities slide
0.06 blocks a frame along x while the camera stands still, the ghost test of a mover the camera maths knows nothing about).
"""
import argparse
import math
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

LAYER_DIR = Path("U:/mcwt/n1-vklayer/x/Library/bin")  # the Khronos validation layer from conda-forge (see docs/decisions/pending/vk5-vulkan-device.md)
MOTIONS = {"still": {}, "pan": {"MC_SCENE_PAN": "0.5"}, "move": {"MC_SCENE_MOVE": "0.06"}}


def variants(scale, sharpness):
    return {
        "ref": {"MC_RENDER_SCALE": "100", "MC_UPSCALER": "bilinear"},
        "bilinear": {"MC_RENDER_SCALE": str(scale), "MC_UPSCALER": "bilinear"},
        "taau": {"MC_RENDER_SCALE": str(scale), "MC_UPSCALER": "taau", "MC_TAAU_SHARPNESS": str(sharpness)},
    }


def run_sequence(scene, exe, env_extra, out_dir, frames, validation):
    """Renders `frames` frames of the scene with `env_extra` and dumps each as a PNG into `out_dir`; returns the log text."""
    path, keys, opts = screens.load_scene(scene)
    gold = screens.gold_dir(scene)
    if not (gold / "world").exists():
        raise SystemExit(f"{scene}: no oracle capture of {gold.name} yet (run: screens.py oracle {gold.name})")
    game = screens.RUN / scene / "game-taau"
    if game.exists():
        shutil.rmtree(game)
    screens.write_options(game, opts)
    shutil.copytree(gold / "world", game / "saves" / keys.get("save", "scene"))
    shutil.copy(gold / "chunks.txt", game / "chunks.txt")
    for extra in ("clientlight.nbt", "particles.txt", "outline.txt"):
        if (gold / extra).exists():
            shutil.copy(gold / extra, game / extra)
    if out_dir.exists():
        shutil.rmtree(out_dir)
    out_dir.mkdir(parents=True)
    shot = screens.RUN / scene / "taau-unused.png"
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--scene", str(path), "--screenshot", str(shot),
           "--width", keys.get("width", "854"), "--height", keys.get("height", "480")]
    env = {k: v for k, v in os.environ.items() if not (k.startswith("MC_GFX_") or k.startswith("MC_SCENE_") or k in ("MC_RENDER_SCALE", "MC_UPSCALER", "MC_TAAU_SHARPNESS", "MC_ANIM_RUN", "MC_ANIM_DUMP"))}
    env.update({"MC_NO_FOCUS": "1", **screens.VANILLA_LOOK_ENV, "MC_ANIM_RUN": str(frames), "MC_ANIM_DUMP": str(out_dir), "MC_SCENE_FBO": "1"})
    env.update({k[4:]: v for k, v in keys.items() if k.startswith("env.")})
    env["MC_GFX_RENDERER"] = "vulkan"
    if validation:
        env["MC_VK_VALIDATION"] = "1"
        if LAYER_DIR.exists():
            env["VK_LAYER_PATH"] = str(LAYER_DIR)
    env.update(env_extra)
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=900, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    shutil.rmtree(game, ignore_errors=True)
    got = sorted(out_dir.glob("frame_*.png"))
    if len(got) < frames:
        print(r.stdout[-3000:])
        raise SystemExit(f"{scene}: {len(got)} of {frames} frames dumped")
    return r.stdout


def load(path):
    w, h, px = screendiff.read_png(path)
    return w, h, bytes(px)


def rmse(a, b, box=None, w=None):
    """Root mean square difference of two RGB byte strings (in levels of 255), optionally inside the box (x0, y0, x1, y1), inclusive."""
    if box is None:
        n = len(a)
        return math.sqrt(sum((x - y) * (x - y) for x, y in zip(a, b)) / n)
    x0, y0, x1, y1 = box
    tot = n = 0
    for y in range(y0, y1 + 1):
        ra, rb = a[(y * w + x0) * 3:(y * w + x1 + 1) * 3], b[(y * w + x0) * 3:(y * w + x1 + 1) * 3]
        tot += sum((x - z) * (x - z) for x, z in zip(ra, rb))
        n += len(ra)
    return math.sqrt(tot / max(n, 1))


def crop_strip(images, w, box, zoom, out):
    """The box of each image (RGB bytes of width w) side by side, enlarged `zoom` times (nearest neighbour)."""
    x0, y0, x1, y1 = box
    cw, ch, gap = x1 - x0 + 1, y1 - y0 + 1, 4
    out_w = cw * zoom * len(images) + gap * (len(images) - 1)
    data = bytearray(out_w * ch * zoom * 3)
    for k, img in enumerate(images):
        for y in range(ch):
            row = bytearray()
            for x in range(cw):
                o = ((y0 + y) * w + x0 + x) * 3
                row += img[o:o + 3] * zoom
            for sy in range(zoom):
                q = ((y * zoom + sy) * out_w + k * (cw * zoom + gap)) * 3
                data[q:q + len(row)] = row
    screendiff.write_png(out, out_w, ch * zoom, data)


def side_by_side(images, w, h, out):
    gap = 4
    out_w = w * len(images) + gap * (len(images) - 1)
    data = bytearray(out_w * h * 3)
    for k, img in enumerate(images):
        for y in range(h):
            q = (y * out_w + k * (w + gap)) * 3
            data[q:q + w * 3] = img[y * w * 3:(y + 1) * w * 3]
    screendiff.write_png(out, out_w, h, data)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--out", default=str(s.ROOT / ".gib" / "new-screens" / "taau"))
    ap.add_argument("--scenes", default="xlow_taau_trees,xlow_taau_mobs,xlow_taau_water")
    ap.add_argument("--scales", default="50,75")
    ap.add_argument("--motions", default="still,pan,move")
    ap.add_argument("--frames", type=int, default=64)
    ap.add_argument("--sharpness", type=int, default=70)
    ap.add_argument("--average", type=int, default=8, help="the rms is the mean over this many of the last frames")
    ap.add_argument("--zoom", type=int, default=4)
    ap.add_argument("--crop", action="append", default=[], help="NAME:SCENE:x0,y0,x1,y1")
    ap.add_argument("--validation", action="store_true")
    ap.add_argument("--skip-ref", action="store_true", help="reuse the native sequences already in the output")
    a = ap.parse_args()
    out = Path(a.out).resolve()
    crops = {}
    for c in a.crop:
        name, scene, box = c.split(":")
        crops.setdefault(scene, []).append((name, tuple(int(v) for v in box.split(","))))
    bad = False
    for scene in [x for x in a.scenes.split(",") if x]:
        for motion in [m for m in a.motions.split(",") if m]:
            if motion == "move" and "mobs" not in scene:
                continue
            for scale in [int(v) for v in a.scales.split(",") if v]:
                tag = f"{motion}_{scale}"
                dirs = {}
                for name, env in variants(scale, a.sharpness).items():
                    d = out / scene / tag / name
                    if name == "ref" and a.skip_ref and d.exists():
                        dirs[name] = d
                        continue
                    log = run_sequence(scene, a.exe, {**env, **MOTIONS[motion]}, d, a.frames, a.validation)
                    dirs[name] = d
                    if a.validation:
                        m = re.findall(r"\[render-vk\] validation: (\d+) errors, (\d+) warnings", log)
                        if not m or m[-1] != ("0", "0"):
                            bad = True
                            print(f"  VALIDATION {scene} {tag} {name}: {m[-1] if m else 'no line'}")
                n = a.frames
                last = {k: load(d / f"frame_{n - 1:03d}.png") for k, d in dirs.items()}
                w, h, _ = last["ref"]
                imgs = [last[k][2] for k in ("ref", "bilinear", "taau")]
                side_by_side(imgs, w, h, out / f"{scene}_{tag}.png")
                for name, box in crops.get(scene, []):
                    crop_strip(imgs, w, box, a.zoom, out / f"{scene}_{tag}_{name}.png")
                # (the mean over the last frames: one frame depends on the animation phase and the jitter's place in its cycle)
                tail = {k: [load(d / f"frame_{i:03d}.png")[2] for i in range(n - a.average, n)] for k, d in dirs.items()}
                mean = {k: sum(rmse(x, r) for x, r in zip(tail[k], tail["ref"])) / a.average for k in ("bilinear", "taau")}
                line = (f"{scene:18} {tag:9} rms vs native (mean of the last {a.average}): bilinear {mean['bilinear']:6.2f}  taau {mean['taau']:6.2f}"
                        f" | last frame: {rmse(last['bilinear'][2], last['ref'][2]):6.2f} / {rmse(last['taau'][2], last['ref'][2]):6.2f}")
                for name, box in crops.get(scene, []):
                    line += f" | {name}: {rmse(last['bilinear'][2], last['ref'][2], box, w):5.2f} / {rmse(last['taau'][2], last['ref'][2], box, w):5.2f}"
                if motion == "still":
                    prev = {k: load(d / f"frame_{n - 2:03d}.png")[2] for k, d in dirs.items()}
                    line += f" | flicker (last two frames): bilinear {rmse(last['bilinear'][2], prev['bilinear']):5.2f}  taau {rmse(last['taau'][2], prev['taau']):5.2f}"
                print(line)
    print("VALIDATION BAD" if bad else "DONE")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
