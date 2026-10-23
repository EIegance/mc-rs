"""SOD-6's picture gate: `MC_GFX_DIFF=section_graph:N:seed[:radius[:vertical]]` on screenshot scenes, with either renderer.

    python -I tools/scripts/graph_diff.py [--exe EXE] [--renderer vulkan|gl] [--n 2000] [--seed 7] [--radius R] [--vradius V] SCENE...

For each scene the Rust client loads the scene's world as screens.py does (`render_rust`), draws N random cameras round the scene's camera
(any yaw and pitch, the position moved by up to `radius` blocks) once with the section graph held back and once with it, compares the two
frames byte for byte and exits (crates/client/src/main.rs `gfx_diff`). Prints the client's summary line per scene and ends with
`GRAPH DIFF OK n/n` or `GRAPH DIFF FAILED ...`. A scene passes when every camera is identical and the graph left sections out.
The renderer's graph key is switched on for the run (`section_graph` / `section_graph_gl`). `--watertight on|off` sets `vk_watertight_seams` (SOD-6b: with
it on the Vulkan graph lets the faces on a section's box block, and the picture is still identical with and without the graph).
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
    ap.add_argument("--renderer", choices=["vulkan", "gl"], default="vulkan")
    ap.add_argument("--n", type=int, default=2000)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--watertight", choices=["on", "off"], default=None, help="vk_watertight_seams for the run (default: the client's default)")
    ap.add_argument("--gpu-culling", choices=["on", "off"], default=None, help="gpu_culling for the run (off: the CPU draw lists, whose order is deterministic)")
    ap.add_argument("--radius", type=float, default=None)
    ap.add_argument("--vradius", type=float, default=None)
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    spec = f"section_graph:{a.n}:{a.seed}"
    if a.radius is not None:
        spec += f":{a.radius}"
        if a.vradius is not None:
            spec += f":{a.vradius}"
    os.environ["MC_GFX_DIFF"] = spec
    os.environ["MC_GFX_RENDERER"] = a.renderer
    os.environ["MC_GFX_SECTION_GRAPH" if a.renderer == "vulkan" else "MC_GFX_SECTION_GRAPH_GL"] = "on"
    if a.watertight:
        os.environ["MC_GFX_VK_WATERTIGHT_SEAMS"] = a.watertight
    if a.gpu_culling:
        os.environ["MC_GFX_GPU_CULLING"] = a.gpu_culling
    bad = []
    for name in a.scenes:
        try:
            screens.render_rust(name, Path(a.exe))
        except SystemExit:
            pass  # (the client exits after the diff without a screenshot)
        log = (screens.RUN / name / "rust.log").read_text(encoding="utf-8", errors="replace")
        m = re.findall(r"^\[gfx-diff\] section_graph (\d+) cameras: (\d+) identical, (\d+) differ; (\d+) of (\d+) sections skipped$", log, re.M)
        if not m:
            print(f"{name:16} NO RESULT (see {screens.RUN / name / 'rust.log'})")
            print(log[-2000:])
            bad.append(name)
            continue
        n, same, differ, culled, tested = (int(v) for v in m[-1])
        ok = differ == 0 and culled > 0 and same == n
        share = 100.0 * culled / max(tested, 1)
        print(f"{name:16} {a.renderer:6} {n} cameras: {same} identical, {differ} differ; {culled} of {tested} section draws left out ({share:.1f} %)  {'ok' if ok else 'FAILED'}", flush=True)
        if not ok:
            for line in log.splitlines():
                if line.startswith("[gfx-diff] camera"):
                    print("   ", line)
            bad.append(name)
    if bad:
        print(f"GRAPH DIFF FAILED {len(bad)} of {len(a.scenes)}: {', '.join(bad)}")
        return 1
    print(f"GRAPH DIFF OK {len(a.scenes)}/{len(a.scenes)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
