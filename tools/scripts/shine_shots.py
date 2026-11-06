"""SHINE's A/B pictures (docs/extensions/shine/PLAN.md): the dark hall `shine_dark` with the emissive glow off and on, Vulkan.

    python -I tools/scripts/shine_shots.py [--exe EXE] [--scene SCENE] [--out DIR] [--only NAME,NAME]

Renders SCENE (default `shine_dark`) with the Rust client and writes `<out>/<name>.png` (default `U:/mcwt/reports/shine`) for `off` (the default
options: vanilla's lighting), `on` (`shine_emissive=on`, `shine_glow=100`) and `half` (`shine_glow=50`). The options go in as `MC_GFX_*` variables, which
win over any options file. Prints, per picture, the share of pixels that differ from `off`.
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screendiff  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

# name -> MC_GFX_* options
VARIANTS = {
    "off": {},
    "on": {"SHINE_EMISSIVE": "on", "SHINE_GLOW": "100"},
    "half": {"SHINE_EMISSIVE": "on", "SHINE_GLOW": "50"},
}


def ensure_world(scene):
    """The synthetic world of the scene (tools/screens/build_world.py `shine`) into the scene's capture dir; there is no oracle capture of it."""
    gold = screens.GOLD / scene
    if (gold / "world").exists() and (gold / "chunks.txt").exists():
        return
    shutil.rmtree(gold, ignore_errors=True)
    gold.mkdir(parents=True)
    subprocess.run([sys.executable, "-I", str(screens.SRC / "build_world.py"), "shine", str(gold / "world")], check=True)
    # (the hall is x 8..48, z 7..15: chunks 0..3 by 0, and the ring round them; the saves hold region r.0.0 only)
    chunks = [(cx, cz) for cx in range(0, 5) for cz in range(0, 2)]
    (gold / "chunks.txt").write_text("".join(f"{cx} {cz}\n" for cx, cz in chunks), encoding="utf-8")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--scene", default="shine_dark")
    ap.add_argument("--out", default="U:/mcwt/reports/shine")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    ensure_world(a.scene)
    names = [n for n in a.only.split(",") if n] or list(VARIANTS)
    base = None
    for name in names:
        for k in [k for k in os.environ if k.startswith("MC_GFX_")]:
            del os.environ[k]
        os.environ["MC_GFX_RENDERER"] = "vulkan"
        for k, v in VARIANTS[name].items():
            os.environ["MC_GFX_" + k] = v
        screens.render_rust(a.scene, Path(a.exe))
        run = screens.RUN / a.scene
        dst = out / f"{a.scene}_{name}.png"
        shutil.copyfile(run / "rust.png", dst)
        if name == "off":
            base = dst
        share = ""
        if base is not None and name != "off":
            w, h, A = screendiff.read_png(base)
            _, _, B = screendiff.read_png(dst)
            diff = sum(1 for i in range(0, w * h * 3, 3) if A[i:i + 3] != B[i:i + 3])
            share = f"  differs from off in {100.0 * diff / (w * h):.2f} % of the pixels"
        print(f"{name:6} -> {dst}{share}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
