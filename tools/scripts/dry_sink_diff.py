"""SOD-17's picture gate: `MC_GFX_DIFF=vk_dry_entities_sink:N:seed[:radius[:vertical]]` on screenshot scenes, with the Vulkan renderer.

    python -I tools/scripts/dry_sink_diff.py [--exe EXE] [--n 2000] [--seed 7] [--radius R] [--vradius V] [--force-dry] [--tier T] SCENE...

For each scene the Rust client loads the scene's world as screens.py does (`render_rust`), draws N random cameras round the scene's camera (any yaw
and pitch, the position moved by up to `radius` blocks) once with the dry sink off (every GL call of a hidden entity reaches the emulator) and once
with it on (the emulator gets the net state change), compares the two frames byte for byte and exits (crates/client/src/main.rs `gfx_diff`).
Prints the client's summary line per scene and ends with `DRY SINK DIFF OK n/n` or `... FAILED ...`. A scene passes when every camera is identical
and the sink really collected calls (`--allow-idle`: or nothing in the scene is ever hidden).

`--force-dry` sets `MC_OCC_FORCE_DRY=1`: every entity and block entity the culling can judge is drawn dry, hidden or not, so the state they leave
(for every kind of entity the scene has) reaches the rest of the frame; the frames lack the models, but sink on and off must draw the same one.
"""
import argparse
import os
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import screens  # noqa: E402
import setup_reference as s  # noqa: E402


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=str(s.ROOT / "target" / "release" / ("mc-client.exe" if os.name == "nt" else "mc-client")))
    ap.add_argument("--n", type=int, default=2000)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--radius", type=float, default=None)
    ap.add_argument("--vradius", type=float, default=None)
    ap.add_argument("--force-dry", action="store_true", help="MC_OCC_FORCE_DRY=1: every judgeable entity is dry")
    ap.add_argument("--allow-idle", action="store_true", help="a scene where nothing is hidden (the sink takes no call) is not a failure")
    ap.add_argument("--tier", default=None, help="MC_GFX_VK_TIER (auto, baseline, modern)")
    ap.add_argument("--emu-thread", choices=["on", "off"], default=None, help="MC_EMU_THREAD for the run")
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    spec = f"vk_dry_entities_sink:{a.n}:{a.seed}"
    if a.radius is not None:
        spec += f":{a.radius}"
        if a.vradius is not None:
            spec += f":{a.vradius}"
    os.environ["MC_GFX_DIFF"] = spec
    os.environ["MC_GFX_RENDERER"] = "vulkan"
    os.environ["MC_NO_FOCUS"] = "1"
    os.environ.pop("MC_EMU_DRY_SINK", None)
    if a.tier:
        os.environ["MC_GFX_VK_TIER"] = a.tier
    if a.emu_thread:
        os.environ["MC_EMU_THREAD"] = "1" if a.emu_thread == "on" else "0"
    if a.force_dry:
        os.environ["MC_OCC_FORCE_DRY"] = "1"
    bad = []
    for name in a.scenes:
        try:
            screens.render_rust(name, Path(a.exe))
        except SystemExit:
            pass  # (the client exits after the diff without a screenshot)
        log = (screens.RUN / name / "rust.log").read_text(encoding="utf-8", errors="replace")
        m = re.findall(r"^\[gfx-diff\] vk_dry_entities_sink (\d+) cameras: (\d+) identical, (\d+) differ; (\d+) of (\d+) GL calls", log, re.M)
        if not m:
            print(f"{name:16} NO RESULT (see {screens.RUN / name / 'rust.log'})")
            print(log[-2000:])
            bad.append(name)
            continue
        n, same, differ, runs, calls = (int(v) for v in m[-1])
        ok = differ == 0 and (calls > 0 or a.allow_idle) and same == n
        print(f"{name:16} {n} cameras: {same} identical, {differ} differ; the sink took {calls} GL calls in {runs} runs  {'ok' if ok else 'FAILED'}", flush=True)
        if not ok:
            for line in log.splitlines():
                if line.startswith("[gfx-diff] camera"):
                    print("   ", line)
            bad.append(name)
    total = len(a.scenes)
    if bad:
        print(f"DRY SINK DIFF FAILED {len(bad)} of {total}: {' '.join(bad)}")
        return 1
    print(f"DRY SINK DIFF OK {total}/{total}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
