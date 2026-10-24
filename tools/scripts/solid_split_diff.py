"""SOD-10's picture gate: `MC_GFX_DIFF=vk_solid_split:N:seed[:radius[:vertical]]` on screenshot scenes, Vulkan renderer.

    python -I tools/scripts/solid_split_diff.py [--exe EXE] [--n 2000] [--seed 1] [--gpu-culling on|off] [--mips 0..4] [--aniso 0|2|4|8|16] SCENE...

For each scene the Rust client loads the scene's world as screens.py does (`render_rust`), draws N random cameras round the scene's camera (any yaw and pitch,
the position moved by up to `radius` blocks) with every quad of the opaque layer alpha tested (the sections meshed without the split), then (after meshing the
world again) with the solid quads in their own pass without `discard`, compares the frames byte for byte and exits (crates/client/src/main.rs `palette_diff`).
Ends with `SOLID SPLIT DIFF OK n/n` or `... FAILED ...`.

Two modes, as for SOD-15 (the GPU-made opaque pass has its own noise: VK11's atomic append orders the commands of a region by thread timing, so a coplanar tie
flips a pixel in a few cameras with or without the switch):
  * `--gpu-culling off` (the CPU draw lists, a deterministic order): every camera must be identical.
  * `--gpu-culling on` (the default): at most `--max-differ` cameras per scene may differ (`--key particle_culling` at the same cameras measures the noise floor).
`--mips N --aniso A` run the same with the atlas' mip chain and the anisotropic filter (the solid quads must survive every level and tap).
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
    ap.add_argument("--key", default="vk_solid_split", help="the switch (particle_culling = the no-op baseline for the noise floor)")
    ap.add_argument("--radius", type=float, default=None)
    ap.add_argument("--vradius", type=float, default=None)
    ap.add_argument("--gpu-culling", choices=["on", "off"], default="on")
    ap.add_argument("--mips", type=int, default=0, help="mipmap_levels (0 = vanilla, no mip chain)")
    ap.add_argument("--aniso", type=int, default=0, help="anisotropic (0 = off; needs --mips)")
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
    os.environ["MC_GFX_MIPMAP_LEVELS"] = str(a.mips) if a.mips else "off"
    os.environ["MC_GFX_ANISOTROPIC"] = str(a.aniso) if a.aniso else "off"
    bad = []
    pat = re.compile(r"^\[gfx-diff\] " + re.escape(a.key) + r" (\d+) cameras: (\d+) identical, (\d+) differ(?:; (\d+) of (\d+) .*)?$", re.M)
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
        n, same, differ, solid, listed = (int(v or 0) for v in m[-1])
        ok = differ <= a.max_differ and same + differ == n
        if a.key == "vk_solid_split":
            ok = ok and solid > 0
        print(f"{name:16} {n} cameras: {same} identical, {differ} differ; {solid} of {listed} opaque quads solid  {'ok' if ok else 'FAILED'}", flush=True)
        if differ:
            for line in log.splitlines():
                if line.startswith("[gfx-diff] camera"):
                    print("   ", line)
        if not ok:
            bad.append(name)
    if bad:
        print(f"SOLID SPLIT DIFF FAILED {len(bad)} of {len(a.scenes)}: {', '.join(bad)}")
        return 1
    print(f"SOLID SPLIT DIFF OK {len(a.scenes)}/{len(a.scenes)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
