"""SOD-15's picture gate: `MC_GFX_DIFF=vk_opaque_front_to_back:N:seed[:radius[:vertical]]` on screenshot scenes, Vulkan renderer.

    python -I tools/scripts/front_to_back_diff.py [--exe EXE] [--n 2000] [--seed 1] [--key KEY] [--gpu-culling on|off] SCENE...

For each scene the Rust client loads the scene's world as screens.py does (`render_rust`), draws N random cameras round the scene's camera
(any yaw and pitch, the position moved by up to `radius` blocks) once with the opaque pass' regions in slot order and once nearest first
(`vk_opaque_front_to_back`, SOD-15), compares the two frames byte for byte and exits (crates/client/src/main.rs `gfx_diff`). Ends with
`FRONT TO BACK DIFF OK n/n` or `... FAILED ...`.

Two modes, because the GPU-made opaque pass has its own noise (VK11's atomic append orders the commands of a region by thread timing, so a coplanar
tie flips a pixel in a few cameras with or without the switch; `translucent_diff.py` and `graph_diff.py` note the same):
  * `--gpu-culling off` (the CPU draw lists, a deterministic order: the grouped pass sorts its groups with the key too): every camera must be identical.
  * `--gpu-culling on` (the default): the sorted run must show some regions sorted. `--key particle_culling` (a no-op toggle for the opaque pass) at the same
    cameras measures the noise floor: the number of differing cameras with the sort must not exceed the floor's by more than chance (`--max-differ`).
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
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--key", default="vk_opaque_front_to_back", help="the switch (particle_culling = the no-op baseline for the noise floor)")
    ap.add_argument("--radius", type=float, default=None)
    ap.add_argument("--vradius", type=float, default=None)
    ap.add_argument("--gpu-culling", choices=["on", "off"], default="on")
    ap.add_argument("--max-differ", type=int, default=None, help="cameras that may differ per scene (the GPU culling's noise; default 0 with --gpu-culling off, 40 with on)")
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    if a.max_differ is None:
        a.max_differ = 40 if a.gpu_culling == "on" else 0
    spec = f"{a.key}:{a.n}:{a.seed}"
    if a.radius is not None:
        spec += f":{a.radius}"
        if a.vradius is not None:
            spec += f":{a.vradius}"
    os.environ["MC_GFX_DIFF"] = spec
    os.environ["MC_GFX_RENDERER"] = "vulkan"
    os.environ["MC_GFX_GPU_CULLING"] = a.gpu_culling
    bad = []
    pat = re.compile(r"^\[gfx-diff\] " + re.escape(a.key) + r" (\d+) cameras: (\d+) identical, (\d+) differ; (\d+) of (\d+) .*$", re.M)
    for name in a.scenes:
        try:
            screens.render_rust(name, Path(a.exe))
        except SystemExit:
            pass  # (the client exits after the diff without a screenshot)
        log = (screens.RUN / name / "rust.log").read_text(encoding="utf-8", errors="replace")
        m = pat.findall(log)
        if not m:
            print(f"{name:16} NO RESULT (see {screens.RUN / name / 'rust.log'})")
            print(log[-2000:])
            bad.append(name)
            continue
        n, same, differ, sorted_, listed = (int(v) for v in m[-1])
        ok = differ <= a.max_differ and same + differ == n
        if a.key == "vk_opaque_front_to_back":
            ok = ok and sorted_ > 0
        print(f"{name:16} {n} cameras: {same} identical, {differ} differ; {sorted_} of {listed} regions {'sorted' if a.key == 'vk_opaque_front_to_back' else 'counted'}  {'ok' if ok else 'FAILED'}", flush=True)
        if differ:
            for line in log.splitlines():
                if line.startswith("[gfx-diff] camera"):
                    print("   ", line)
        if not ok:
            bad.append(name)
    if bad:
        print(f"FRONT TO BACK DIFF FAILED {len(bad)} of {len(a.scenes)}: {', '.join(bad)}")
        return 1
    print(f"FRONT TO BACK DIFF OK {len(a.scenes)}/{len(a.scenes)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
