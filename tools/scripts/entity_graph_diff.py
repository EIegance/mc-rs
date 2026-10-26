"""SOD-9's picture gate: `MC_GFX_DIFF=entity_graph_cull:N:seed[:radius[:vertical]]` on screenshot scenes, with either renderer.

    python -I tools/scripts/entity_graph_diff.py [--exe EXE] [--renderer vulkan|gl] [--n 2000] [--seed 7] [--radius R] [--vradius V] SCENE...

For each scene the Rust client loads the scene's world as screens.py does (`render_rust`), draws N random cameras round the scene's camera
(any yaw and pitch, the position moved by up to `radius` blocks) once with the entities and chests that
the section graph did not reach drawn in full and once drawn dry, compares the two frames byte for byte and exits (crates/client/src/main.rs `gfx_diff`).
Occlusion culling (C1) is switched off for the run, so the graph rule alone hides things. Prints the client's summary line per scene and ends with
`ENTITY ENTITY GRAPH DIFF OK n/n` or `... FAILED ...`. A scene passes when every camera is identical and the rule hid something (`--allow-idle`: or nothing in the
scene is ever hidden). The renderer's graph key is switched on for the run (`section_graph` / `section_graph_gl`).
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
    ap.add_argument("--allow-idle", action="store_true", help="a scene where nothing is hidden is not a failure")
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    spec = f"entity_graph_cull:{a.n}:{a.seed}"
    if a.radius is not None:
        spec += f":{a.radius}"
        if a.vradius is not None:
            spec += f":{a.vradius}"
    os.environ["MC_GFX_DIFF"] = spec
    os.environ["MC_GFX_RENDERER"] = a.renderer
    os.environ["MC_OCCLUSION_CULLING"] = "off"
    os.environ["MC_NO_FOCUS"] = "1"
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
        m = re.findall(r"^\[gfx-diff\] entity_graph_cull (\d+) cameras: (\d+) identical, (\d+) differ; (\d+) of (\d+) entities and chests skipped$", log, re.M)
        if not m:
            print(f"{name:16} NO RESULT (see {screens.RUN / name / 'rust.log'})")
            print(log[-2000:])
            bad.append(name)
            continue
        n, same, differ, culled, tested = (int(v) for v in m[-1])
        ok = differ == 0 and (culled > 0 or a.allow_idle) and same == n
        share = 100.0 * culled / max(tested, 1)
        print(f"{name:16} {a.renderer:6} {n} cameras: {same} identical, {differ} differ; {culled} of {tested} entities and chests drawn dry ({share:.1f} %)  {'ok' if ok else 'FAILED'}", flush=True)
        if not ok:
            for line in log.splitlines():
                if line.startswith("[gfx-diff] camera"):
                    print("   ", line)
            bad.append(name)
    if bad:
        print(f"ENTITY GRAPH DIFF FAILED {len(bad)} of {len(a.scenes)}: {', '.join(bad)}")
        return 1
    print(f"ENTITY GRAPH DIFF OK {len(a.scenes)}/{len(a.scenes)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
