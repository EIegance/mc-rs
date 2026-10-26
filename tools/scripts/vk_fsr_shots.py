"""The upscaler look study (LOWEND-4, docs/decisions/pending/lowend-4-fsr.md): one frame of a scene with the Vulkan renderer at render scale 50 / 75 % with
every upscaler (Nearest, Bilinear, Sharp Bilinear, FSR 1, TAAU) beside the native picture (100 %).

    python -I tools/scripts/vk_fsr_shots.py [--exe EXE] [--out DIR] [--scenes xlow_taau_trees,xlow_taau_mobs,xlow_taau_water,xlow_scale50_hand]
        [--scales 50,75] [--sharpness 50] [--taau-sharpness 70] [--taau-frames 40] [--crop NAME:SCENE:x0,y0,x1,y1 ...] [--zoom 4] [--validation]

For every scene and scale it runs the client for the variants `ref` (100 %), `nearest`, `bilinear`, `sharp`, `fsr`, `taau` (a still camera: TAAU gets `--taau-frames`
frames to converge, the others 2) and writes the last frame of each as `<out>/<scene>_<scale>_<variant>.png`, the crops of all variants side by side enlarged
(`<scene>_<scale>_<crop>.png`), and prints the root mean square difference of each variant from the native picture (whole frame and crops, levels of 255; lower is
closer to native). `--validation` runs the Khronos layer and requires 0 errors / 0 warnings. The default output is `.gib/new-screens/fsr` (not in git).
"""
import argparse
import os
import re
import shutil
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import setup_reference as s  # noqa: E402
import vk_taau_shots as t  # noqa: E402

VARIANTS = ("ref", "nearest", "bilinear", "sharp", "fsr", "taau")


def variant_env(name, scale, sharpness, taau_sharpness):
    if name == "ref":
        return {"MC_RENDER_SCALE": "100", "MC_UPSCALER": "bilinear"}
    env = {"MC_RENDER_SCALE": str(scale), "MC_UPSCALER": name, "MC_UPSCALE_SHARPNESS": str(sharpness)}
    if name == "taau":
        env["MC_TAAU_SHARPNESS"] = str(taau_sharpness)
    return env


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--out", default=str(s.ROOT / ".gib" / "new-screens" / "fsr"))
    ap.add_argument("--scenes", default="xlow_taau_trees,xlow_taau_mobs,xlow_taau_water,xlow_scale50_hand")
    ap.add_argument("--scales", default="50,75")
    ap.add_argument("--sharpness", type=int, default=50)
    ap.add_argument("--taau-sharpness", type=int, default=70)
    ap.add_argument("--taau-frames", type=int, default=40)
    ap.add_argument("--zoom", type=int, default=4)
    ap.add_argument("--crop", action="append", default=[], help="NAME:SCENE:x0,y0,x1,y1")
    ap.add_argument("--variants", default=",".join(VARIANTS))
    ap.add_argument("--validation", action="store_true")
    a = ap.parse_args()
    out = Path(a.out).resolve()
    out.mkdir(parents=True, exist_ok=True)
    crops = {}
    for c in a.crop:
        name, scene, box = c.split(":")
        crops.setdefault(scene, []).append((name, tuple(int(v) for v in box.split(","))))
    names = [v for v in a.variants.split(",") if v]
    bad = False
    for scene in [x for x in a.scenes.split(",") if x]:
        for scale in [int(v) for v in a.scales.split(",") if v]:
            last = {}
            for name in names:
                frames = a.taau_frames if name == "taau" else 2
                seq = out / "_seq" / scene / str(scale) / name
                log = t.run_sequence(scene, a.exe, variant_env(name, scale, a.sharpness, a.taau_sharpness), seq, frames, a.validation)
                if a.validation:
                    m = re.findall(r"\[render-vk\] validation: (\d+) errors, (\d+) warnings", log)
                    if not m or m[-1] != ("0", "0"):
                        bad = True
                        print(f"  VALIDATION {scene} {scale} {name}: {m[-1] if m else 'no line'}")
                png = seq / f"frame_{frames - 1:03d}.png"
                last[name] = t.load(png)
                shutil.copy(png, out / f"{scene}_{scale}_{name}.png")
                shutil.rmtree(seq)
            w, h, _ = last[names[0]]
            ref = last["ref"][2] if "ref" in last else None
            # (the crops: left to right ref, bilinear, sharp, fsr, taau; Nearest only in the whole-frame pictures)
            strip = [k for k in ("ref", "bilinear", "sharp", "fsr", "taau") if k in last]
            imgs = [last[k][2] for k in strip]
            for cname, box in crops.get(scene, []):
                t.crop_strip(imgs, w, box, a.zoom, out / f"{scene}_{scale}_{cname}.png")
            if ref is None:
                continue
            line = f"{scene:20} {scale:3} % rms vs native:"
            for k in names:
                if k != "ref":
                    line += f" {k} {t.rmse(last[k][2], ref):6.2f}"
            for cname, box in crops.get(scene, []):
                line += f" | {cname}:"
                for k in names:
                    if k != "ref":
                        line += f" {k} {t.rmse(last[k][2], ref, box, w):5.2f}"
            print(line, flush=True)
    shutil.rmtree(out / "_seq", ignore_errors=True)
    print("VALIDATION BAD" if bad else "DONE")
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
