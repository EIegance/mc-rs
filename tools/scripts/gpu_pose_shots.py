"""E2-2's look proof (docs/extensions/perf/E2-GPU-POSE-PLAN.md): the entity scenes drawn with the part matrices on the emulator thread (A, `vk_gpu_pose` off) and by
the GPU's compute pass (B, on), side by side with the heat map |A - B| x 8, and the numbers.

    python -I tools/scripts/gpu_pose_shots.py --exe mc-client.exe [--size 1920x1080] [--scenes par_near_150 ents_hurt ...] [--motion par_near_150] [--frames 9] [--out DIR]

Per scene `<out>/<scene>-{off,on,heat}.png` and one line in `<out>/numbers.txt`: the share of pixels that differ (any channel), the mean difference over the
changed ones, the 99th percentile and the largest channel difference. `--motion SCENE` (0 to skip) adds a strip: `--frames` pictures of the scene taken 2 ticks
apart (the mobs animate; the same ticks in A and B), the strip of A, the strip of B and the strip of the heat maps, to show shimmer between frames.

The game runs through `screens.render_rust` (bgproc: no focus, no cursor) with `MC_EMU_GPU_POSE=0|1` (the variable the bench tools use; it wins over the option),
the Vulkan renderer, the emulator thread and the scene drawn offscreen (`MC_SCENE_FBO=1`). Default output `U:/mcwt/reports/gpu-pose/`.
"""
import argparse
import os
import re
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

SCENES = ["par_near_150", "ents_passive", "ents_hostile", "ents_players", "ents_horses", "ents_hurt", "ents_glint", "ents_villagers", "ents_night"]


def sized(scenes, size, tmp, wait_add=None):
    """Copies of the scenes' files with the size set (and `wait` raised by `wait_add` ticks)."""
    w, h = size.split("x")
    d = Path(tmp) / size
    d.mkdir(parents=True, exist_ok=True)
    for sc, add in scenes:
        lines = [l for l in (s.ROOT / "tools" / "screens" / "scenes" / f"{sc.split('@')[0]}.txt").read_text(encoding="utf-8").splitlines() if not re.match(r"\s*(width|height)\s*=", l)]
        if add:
            lines = [re.sub(r"^(\s*wait\s*=\s*)(\d+)", lambda m: f"{m.group(1)}{int(m.group(2)) + add}", l) for l in lines]
        (d / f"{sc}.txt").write_text("\n".join([*lines, f"width={w}", f"height={h}"]) + "\n", encoding="utf-8")
    return d


def render(scene, exe, on, dest):
    """One picture of `scene` with the option off / on, copied to `dest`."""
    env = {"MC_GFX_RENDERER": "vulkan", "MC_GFX_VK_TIER": "modern", "MC_EMU_GPU_POSE": "1" if on else "0", "MC_GFX_FPS_LIMIT": "unlimited", "MC_SCENE_FBO": "1", "MC_NO_FOCUS": "1"}
    saved = {k: os.environ.get(k) for k in env}
    os.environ.update(env)
    try:
        screens.render_rust(scene, exe)
    finally:
        for k, v in saved.items():
            if v is None:
                os.environ.pop(k, None)
            else:
                os.environ[k] = v
    src = screens.RUN / scene / "rust.png"
    dest.parent.mkdir(parents=True, exist_ok=True)
    dest.write_bytes(src.read_bytes())
    log = (screens.RUN / scene / "rust.log").read_text(encoding="utf-8", errors="replace")
    return log


def diff_stats(a_png, b_png, heat_png=None, gain=8):
    w, h, A = screendiff.read_png(a_png)
    _, _, B = screendiff.read_png(b_png)
    n = w * h
    heat = bytearray(n * 3)
    changed, total, worst = 0, 0, []
    for i in range(0, n * 3, 3):
        d0, d1, d2 = abs(A[i] - B[i]), abs(A[i + 1] - B[i + 1]), abs(A[i + 2] - B[i + 2])
        m = max(d0, d1, d2)
        total += d0 + d1 + d2
        g = (A[i] + A[i + 1] + A[i + 2]) // 12  # a dimmed grey copy of A
        if m:
            changed += 1
            worst.append(m)
            v = min(255, m * gain)
            heat[i], heat[i + 1], heat[i + 2] = max(g, v), g, g
        else:
            heat[i], heat[i + 1], heat[i + 2] = g, g, g
    if heat_png is not None:
        screendiff.write_png(heat_png, w, h, bytes(heat))
    worst.sort()
    p99 = worst[int((len(worst) - 1) * 0.99)] if worst else 0
    return {"changed_pct": 100.0 * changed / n, "changed": changed, "mean_changed": (total / (3.0 * changed)) if changed else 0.0, "p99": p99, "max": worst[-1] if worst else 0}


def strip(paths, out):
    imgs = [screendiff.read_png(p) for p in paths]
    w, h = imgs[0][0], imgs[0][1]
    rows = bytearray()
    for y in range(h):
        for iw, _, data in imgs:
            rows += data[y * iw * 3:(y + 1) * iw * 3]
    screendiff.write_png(out, w * len(imgs), h, bytes(rows))


def line(scene, st):
    return f"{scene:16} changed {st['changed_pct']:7.4f} % ({st['changed']} px)  mean over changed {st['mean_changed']:5.2f}  p99 {st['p99']:3d}  max {st['max']:3d}"


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", default=None)
    ap.add_argument("--size", default="1920x1080")
    ap.add_argument("--scenes", nargs="*", default=SCENES)
    ap.add_argument("--motion", default="par_near_150")
    ap.add_argument("--frames", type=int, default=9)
    ap.add_argument("--out", default=os.environ.get("MC_POSE_OUT", "U:/mcwt/reports/gpu-pose"))
    a = ap.parse_args(argv)
    exe = Path(a.exe) if a.exe else s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    numbers = []
    with tempfile.TemporaryDirectory() as tmp:
        names = [(sc, 0) for sc in a.scenes]
        motion = []
        if a.motion and a.motion != "0":
            # (frame k of the strip is the scene with its `wait` raised by 2 k ticks)
            motion = [(f"{a.motion}@{k}", 2 * k) for k in range(a.frames)]
        screens.SCENES = sized(names + motion, a.size, tmp)
        for scene, _ in names:
            pa, pb, ph = out / f"{scene}-off.png", out / f"{scene}-on.png", out / f"{scene}-heat.png"
            render(scene, exe, False, pa)
            log = render(scene, exe, True, pb)
            st = diff_stats(pa, pb, ph)
            numbers.append(line(scene, st))
            print(numbers[-1], flush=True)
            if "[render-vk] GPU model pose" in log:
                print("  note: " + next(l for l in log.splitlines() if "[render-vk] GPU model pose" in l))
        if names:
            # the control: the same scene with the option off twice (what differs by itself: the world's own noise, if any)
            sc = names[0][0]
            render(sc, exe, False, out / f"{sc}-off2.png")
            st = diff_stats(out / f"{sc}-off.png", out / f"{sc}-off2.png")
            numbers.append("control (off vs off)  " + line(sc, st))
            print(numbers[-1], flush=True)
        if motion:
            offs, ons, heats = [], [], []
            for scene, _ in motion:
                pa, pb, ph = out / f"{scene}-off.png", out / f"{scene}-on.png", out / f"{scene}-heat.png"
                render(scene, exe, False, pa)
                render(scene, exe, True, pb)
                st = diff_stats(pa, pb, ph)
                numbers.append(line(scene, st))
                print(numbers[-1], flush=True)
                offs.append(pa), ons.append(pb), heats.append(ph)
            for kind, files in (("off", offs), ("on", ons), ("heat", heats)):
                strip(files, out / f"{a.motion}-motion-{kind}.png")
    (out / "numbers.txt").write_text("\n".join(numbers) + "\n", encoding="utf-8")
    print(f"\nwrote {out}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
