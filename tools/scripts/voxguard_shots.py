"""Renders the two scenes of the guard fix (vox_guard_fight, vox_guard_patrol) with a cross-built mc-client through bgproc (a background window).

    python -I tools/scripts/voxguard_shots.py OUTDIR --exe path/to/mc-client.exe [--renderer vulkan]
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

ROOT = Path(__file__).resolve().parents[2]
GOLDEN = ROOT / "oracle" / "golden" / "screens" / "occl_glass"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("out")
    ap.add_argument("--exe", required=True)
    ap.add_argument("--renderer", default="vulkan")
    ap.add_argument("--scenes", default="vox_guard_fight,vox_guard_patrol")
    ap.add_argument("--jar", default=str(ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    for name in a.scenes.split(","):
        game = out / f"game_{name}"
        if game.exists():
            shutil.rmtree(game)
        (game / "saves").mkdir(parents=True)
        shutil.copytree(GOLDEN / "world", game / "saves" / "scene")
        shutil.copy(GOLDEN / "chunks.txt", game / "chunks.txt")
        shutil.copy(GOLDEN / "options.txt", game / "options.txt")
        lines = (ROOT / "tools" / "screens" / "scenes" / f"{name}.txt").read_text(encoding="utf-8").splitlines()
        keep = [ln for ln in lines if ln.strip() and not ln.startswith("#") and not ln.startswith("golden=") and not ln.startswith("rustonly=")]
        scene = game / "scene.txt"
        scene.write_text("\n".join(keep) + "\n", encoding="utf-8")
        png = out / f"{name}.png"
        env = {**os.environ, "MC_NO_FOCUS": "1", "MC_GFX_RENDERER": a.renderer, "MC_SCENE_FBO": "1"}
        cmd = [a.exe, "--jar", a.jar, "--gameDir", str(game), "--scene", str(scene), "--screenshot", str(png), "--width", "1280", "--height", "720"]
        r = bgproc.run_background(cmd, cwd=game, env=env, timeout=300, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        (out / f"{name}.log").write_text(r.stdout or "", encoding="utf-8")
        print(name, "ok" if png.exists() else f"NO PNG (exit {r.returncode}): {(r.stdout or '')[-400:]}", flush=True)


if __name__ == "__main__":
    main()
