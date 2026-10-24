"""SOD-5's picture gate: `MC_GFX_DIFF=vertex_palette:N:seed[:radius[:vertical]]` on screenshot scenes, with the Vulkan renderer.

    python -I tools/scripts/palette_diff.py [--exe EXE] [--n 2000] [--seed 7] [--watertight on|off] [--gpu-culling on|off] [--radius R] [--vradius V] SCENE...

For each scene the Rust client loads the scene's world as screens.py does (`render_rust`), draws N random cameras round the scene's camera (any
yaw and pitch, the position moved by up to `radius` blocks) with the 28-byte terrain vertices (`vk_vertex_palette=off`), then switches the key
(the terrain drops its sections, the game meshes them again) and draws the same cameras with the 16-byte palette vertices, compares the two frames of
every camera by their hash and exits (crates/client/src/main.rs `palette_diff`). Prints the client's summary line per scene (and the terrain's vertex
bytes of both forms) and ends with `PALETTE DIFF OK n/n` or `PALETTE DIFF FAILED ...`. `--watertight on|off` sets `vk_watertight_seams` for the run,
`--gpu-culling off` draws with the CPU lists (their order is deterministic).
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
    ap.add_argument("--watertight", choices=["on", "off"], default=None, help="vk_watertight_seams for the run (default: the client's default)")
    ap.add_argument("--gpu-culling", choices=["on", "off"], default=None, help="gpu_culling for the run")
    ap.add_argument("--radius", type=float, default=None)
    ap.add_argument("--vradius", type=float, default=None)
    ap.add_argument("scenes", nargs="+")
    a = ap.parse_args()
    spec = f"vertex_palette:{a.n}:{a.seed}"
    if a.radius is not None:
        spec += f":{a.radius}"
        if a.vradius is not None:
            spec += f":{a.vradius}"
    os.environ["MC_GFX_DIFF"] = spec
    os.environ["MC_GFX_RENDERER"] = "vulkan"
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
        m = re.findall(r"^\[gfx-diff\] vertex_palette (\d+) cameras: (\d+) identical, (\d+) differ$", log, re.M)
        if not m:
            print(f"{name:16} NO RESULT (see {screens.RUN / name / 'rust.log'})")
            print(log[-2000:])
            bad.append(name)
            continue
        n, same, differ = (int(v) for v in m[-1])
        stats = re.findall(r"^\[gfx-diff\] (28-byte vertices|palette vertices): (.*)$", log, re.M)
        ok = differ == 0 and same == n and len(stats) == 2
        print(f"{name:16} {n} cameras: {same} identical, {differ} differ  {'ok' if ok else 'FAILED'}", flush=True)
        for kind, line in stats:
            print(f"    {kind}: {line}")
        if not ok:
            for line in log.splitlines():
                if line.startswith("[gfx-diff] camera"):
                    print("   ", line)
            bad.append(name)
    if bad:
        print(f"PALETTE DIFF FAILED {len(bad)} of {len(a.scenes)}: {', '.join(bad)}")
        return 1
    print(f"PALETTE DIFF OK {len(a.scenes)}/{len(a.scenes)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
