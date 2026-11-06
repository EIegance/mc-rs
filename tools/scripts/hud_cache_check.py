"""C10 (hud_cache): the lossless check over the HUD look scenes.

    python -I tools/scripts/hud_cache_check.py [--exe EXE] [--script] [SCENE ...]

Runs the Rust client (built with the Vulkan renderer, `cargo build --release -p client --features client/vulkan`) on the HUD scenes of
tools/screens/scenes (default: every scene with `hudstate=`) with the Vulkan renderer and `MC_HUD_CACHE_CHECK=1`: every frame whose HUD
segment keys are unchanged re-records the segment and compares it with the stored recording (`crates/client/src/hud_cache.rs`). With
`--script` the check mode also drives the HUD's inputs through a fixed script (damage, eating, XP, slot switching, a glint stack ...:
`MC_HUD_CACHE_CHECK=script`). Prints per scene the last `[hud_cache]` summary and any difference; the last line is `HUD CACHE CHECK OK`
when no scene reported a difference and every scene compared at least one segment.
"""
import argparse
import os
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import screens  # noqa: E402
import setup_reference as s  # noqa: E402


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--script", action="store_true", help="MC_HUD_CACHE_CHECK=script: the inputs are driven through the script")
    ap.add_argument("--seeds", type=int, default=1, help="with --script: runs per scene, each with another script (MC_HUD_CACHE_SEED)")
    ap.add_argument("scenes", nargs="*")
    a = ap.parse_args(argv)
    names = a.scenes or sorted(p.stem for p in screens.SCENES.glob("*.txt") if "hudstate=" in p.read_text(encoding="utf-8") and "simlive=" not in p.read_text(encoding="utf-8"))
    os.environ["MC_HUD_CACHE_CHECK"] = "script" if a.script else "1"
    os.environ["MC_GFX_RENDERER"] = "vulkan"
    os.environ["MC_HUD_CACHE"] = "on"
    bad = 0
    runs = [(n, seed) for n in names for seed in range(a.seeds if a.script else 1)]
    for n, seed in runs:
        os.environ["MC_HUD_CACHE_SEED"] = str(seed)
        screens.render_rust(n, Path(a.exe))
        log = (screens.RUN / n / "rust.log").read_text(encoding="utf-8", errors="replace")
        lines = [l for l in log.splitlines() if l.startswith("[hud_cache]")]
        diffs = [l for l in lines if "differs" in l or "could not be recorded" in l]
        summary = [l for l in lines if "compared" in l]
        compared = int(re.search(r"(\d+) compared", summary[-1]).group(1)) if summary else 0
        state = "ok" if not diffs and compared > 0 else "FAILED"
        bad += state != "ok"
        print(f"{n:24} seed {seed} {state:6} {summary[-1] if summary else 'no summary (fewer than 60 HUD segments?)'}")
        for d in diffs[:5]:
            print("    " + d)
    print("HUD CACHE CHECK OK" if not bad else f"HUD CACHE CHECK FAILED: {bad} of {len(runs)} runs")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
