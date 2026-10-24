"""SOD-16's picture gate: `MC_GFX_DIFF=entity_indirect:N:seed[:radius[:vertical]]` on screenshot scenes, with the Vulkan renderer.

    python -I tools/scripts/entity_indirect_diff.py [--exe EXE] [--n 2000] [--seed 7] [--radius R] [--vradius V] [--gpu-culling on|off] SCENE...

For each scene the Rust client loads the scene's world as screens.py does (`render_rust`), draws N random cameras round the scene's camera (any yaw
and pitch, the position moved by up to `radius` blocks) once with one draw per mesh and once with one indirect call per bindless entity batch,
compares the two frames byte for byte and exits (crates/client/src/main.rs `gfx_diff`). Prints the client's summary line per scene and ends with
`ENTITY INDIRECT DIFF OK n/n` or `... FAILED ...`. A scene passes when every camera is identical and indirect calls were really made (the modern
tier is asked for with `MC_GFX_VK_TIER=modern`; a card without bindless textures fails the run, as it would test nothing).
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
    ap.add_argument("--gpu-culling", choices=["on", "off"], default=None, help="gpu_culling for the run")
    ap.add_argument("--radius", type=float, default=None)
    ap.add_argument("--vradius", type=float, default=None)
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    spec = f"entity_indirect:{a.n}:{a.seed}"
    if a.radius is not None:
        spec += f":{a.radius}"
        if a.vradius is not None:
            spec += f":{a.vradius}"
    os.environ["MC_GFX_DIFF"] = spec
    os.environ["MC_GFX_RENDERER"] = "vulkan"
    os.environ["MC_GFX_VK_TIER"] = "modern"
    if a.gpu_culling:
        os.environ["MC_GFX_GPU_CULLING"] = a.gpu_culling
    bad = []
    for name in a.scenes:
        try:
            screens.render_rust(name, Path(a.exe))
        except SystemExit:
            pass  # (the client exits after the diff without a screenshot)
        log = (screens.RUN / name / "rust.log").read_text(encoding="utf-8", errors="replace")
        m = re.findall(r"^\[gfx-diff\] entity_indirect (\d+) cameras: (\d+) identical, (\d+) differ; (\d+) of (\d+) entity batches skipped$", log, re.M)
        if not m:
            print(f"{name:16} NO RESULT (see {screens.RUN / name / 'rust.log'})")
            print(log[-2000:])
            bad.append(name)
            continue
        n, same, differ, indirect, batches = (int(v) for v in m[-1])
        ok = differ == 0 and indirect > 0 and same == n
        print(f"{name:16} {n} cameras: {same} identical, {differ} differ; {indirect} of {batches} entity batches drawn indirect  {'ok' if ok else 'FAILED'}", flush=True)
        if not ok:
            for line in log.splitlines():
                if line.startswith("[gfx-diff] camera"):
                    print("   ", line)
            bad.append(name)
    if bad:
        print(f"ENTITY INDIRECT DIFF FAILED {len(bad)} of {len(a.scenes)}: {', '.join(bad)}")
        return 1
    print(f"ENTITY INDIRECT DIFF OK {len(a.scenes)}/{len(a.scenes)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
