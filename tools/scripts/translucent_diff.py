"""SOD-7's picture gate: `MC_GFX_DIFF=vk_gpu_translucent:N:seed[:radius[:vertical]]` on screenshot scenes, Vulkan renderer.

    python -I tools/scripts/translucent_diff.py [--exe EXE] [--n 300] [--seed 7] [--radius R] [--vradius V] SCENE...

For each scene the Rust client loads the scene's world as screens.py does (`render_rust`), draws N random cameras round the scene's camera
(any yaw and pitch, the position moved by up to `radius` blocks) once with the translucent pass' commands built on the CPU (VK10's draw list)
and once with the ordered compaction on the GPU (`vk_gpu_translucent`, SOD-7), compares the two frames byte for byte and exits
(crates/client/src/main.rs `gfx_diff`). Prints the client's summary line per scene and ends with `TRANSLUCENT DIFF OK n/n` or
`TRANSLUCENT DIFF FAILED ...`. A scene passes when every camera is identical and the GPU made the commands of some translucent sections.
`--gpu-culling off` keeps the opaque pass on the CPU (deterministic order): the cleanest proof, the translucent switch still works without the GPU culling.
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
    ap.add_argument("--n", type=int, default=300)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--radius", type=float, default=None)
    ap.add_argument("--vradius", type=float, default=None)
    ap.add_argument("--gpu-culling", choices=["on", "off"], default="on", help="gpu_culling for the run. off: the opaque pass is VK10's CPU list, whose order is deterministic: "
                    "the unordered atomic append of VK11's opaque pass flips coplanar ties by itself (a pixel in a few of 300 cameras, with or without this switch)")
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    spec = f"vk_gpu_translucent:{a.n}:{a.seed}"
    if a.radius is not None:
        spec += f":{a.radius}"
        if a.vradius is not None:
            spec += f":{a.vradius}"
    os.environ["MC_GFX_DIFF"] = spec
    os.environ["MC_GFX_RENDERER"] = "vulkan"
    os.environ["MC_GFX_GPU_CULLING"] = a.gpu_culling
    bad = []
    for name in a.scenes:
        try:
            screens.render_rust(name, Path(a.exe))
        except SystemExit:
            pass  # (the client exits after the diff without a screenshot)
        log = (screens.RUN / name / "rust.log").read_text(encoding="utf-8", errors="replace")
        m = re.findall(r"^\[gfx-diff\] vk_gpu_translucent (\d+) cameras: (\d+) identical, (\d+) differ; (\d+) of (\d+) translucent sections made on the GPU$", log, re.M)
        if not m:
            print(f"{name:16} NO RESULT (see {screens.RUN / name / 'rust.log'})")
            print(log[-2000:])
            bad.append(name)
            continue
        n, same, differ, gpu, listed = (int(v) for v in m[-1])
        ok = differ == 0 and gpu > 0 and same == n
        print(f"{name:16} {n} cameras: {same} identical, {differ} differ; {gpu} of {listed} translucent section draws made on the GPU  {'ok' if ok else 'FAILED'}", flush=True)
        if not ok:
            for line in log.splitlines():
                if line.startswith("[gfx-diff] camera"):
                    print("   ", line)
            bad.append(name)
    if bad:
        print(f"TRANSLUCENT DIFF FAILED {len(bad)} of {len(a.scenes)}: {', '.join(bad)}")
        return 1
    print(f"TRANSLUCENT DIFF OK {len(a.scenes)}/{len(a.scenes)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
