"""LOWEND-FOG's look check: a screens scene drawn by the Rust client (Vulkan) once per variant, saved next to each other with the pixel difference to the first.

    python -I tools/scripts/fog_shots.py [--exe EXE] [--size 1280x720] [--out DIR] [--variant NAME:ENV=v,ENV=v ...] SCENE[@view]...

The first variant is the reference (default `vanilla:` and `cull:MC_GFX_FOG_CULL=on`). A scene may carry `@view` (a render distance in chunks:
`MC_GFX_RENDER_DISTANCE`, the scene's world must hold that many chunks). The pictures go to DIR (default .gib/new-screens/lowend-fog/, gitignored)
as `<scene>-<view>-<variant>.png`; printed per variant: the share of pixels that differ from the reference (any channel), the mean and the largest
channel difference, and the bounding box of the differing pixels.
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
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402


def render(exe, scene, view, size, env_extra, out):
    path, keys, opts = screens.load_scene(scene)
    gold = screens.gold_dir(scene)
    game = screens.RUN / scene / "game-shots"
    if game.exists():
        shutil.rmtree(game)
    screens.write_options(game, opts)
    shutil.copytree(gold / "world", game / "saves" / keys.get("save", "scene"))
    shutil.copy(gold / "chunks.txt", game / "chunks.txt")
    if out.exists():
        out.unlink()
    w, h = size
    cmd = [str(exe), "--jar", str(s.GAME / "client.jar"), "--gameDir", str(game), "--scene", str(path), "--screenshot", str(out), "--width", str(w), "--height", str(h)]
    env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": "vulkan"}
    env.update({k[4:]: v for k, v in keys.items() if k.startswith("env.")})
    if "# offscreen" in (gold / "chunks.txt").read_text(encoding="utf-8"):
        env["MC_SCENE_FBO"] = "1"
    if view:
        env["MC_GFX_RENDER_DISTANCE"] = str(view)
    env.update(env_extra)
    r = bgproc.run_background(cmd, cwd=game, env=env, timeout=600, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
    shutil.rmtree(game, ignore_errors=True)
    if not out.exists():
        print(r.stdout[-2000:])
        raise SystemExit(f"{scene}: no picture")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / "mc-client.exe"))
    ap.add_argument("--size", default="1280x720")
    ap.add_argument("--out", default=str(s.ROOT / ".gib" / "new-screens" / "lowend-fog"))
    ap.add_argument("--variant", action="append", default=[])
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    a.exe = str(Path(a.exe).resolve())
    variants = []
    for v in a.variant or ["vanilla:", "cull:MC_GFX_FOG_CULL=on"]:
        name, _, envs = v.partition(":")
        variants.append((name, dict(kv.split("=", 1) for kv in envs.split(";" if ";" in envs else ",") if kv)))
    size = tuple(int(v) for v in a.size.split("x"))
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for spec in a.scenes:
        scene, _, view = spec.partition("@")
        ref = None
        for vname, venv in variants:
            png = out / f"{scene}-{view or 'def'}-{vname}.png"
            render(a.exe, scene, int(view) if view else 0, size, venv, png)
            if ref is None:
                ref = png
                print(f"{scene}@{view or 'def'} {vname}: reference {png}")
                continue
            r = screendiff.compare(ref, png, out / f"{scene}-{view or 'def'}-{vname}-diff.png", 0, [])
            print(f"{scene}@{view or 'def'} {vname}: {r['mismatch']:.3f} % of the pixels differ ({r['pixels']}), mean {r['mean']:.4f}, max {r['max']}, boxes {r['boxes'][:3]}  {png}")


if __name__ == "__main__":
    main()
