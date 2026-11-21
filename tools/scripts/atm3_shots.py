"""Screenshots of the biome atmosphere's Simple fog (ATM-3; docs/decisions/pending/atm-3.md).

    python -I tools/scripts/atm3_shots.py --exe EXE --scene SCENE_DIR --out DIR [--main-exe MAIN_EXE] [--only SUBSTR]

SCENE_DIR is what `crates/mc-server/tests/atmos_fog_scene.rs` wrote (`WG_AF_SCENE_DIR`): `world` (no pack), `world_pack` (a fog-only profile on the
border's biome A), `world_deep` (the profile on the Deep tunnel's biome) and `scene.txt` (the eyes). Every picture is one client run through the bench path (the eye pinned) on
the PC's GPU in the background (bgproc: no focus), the master `biome_atmosphere` on, the atmosphere's particles off, the fog tier at its default:
  a-off / a / border / b      in A with the setting `atmos_fog=off` (the game's own fog), then in A, on the border and in B with the haze, all looking at B
  deep-plain / deep-pack      the Deep tunnel at y -97 without and with the profile
  ident-branch / ident-main   the world without a pack (a master on, nothing to draw) with this build and with `--main-exe`: the two must be the same bytes
"""
import argparse
import hashlib
import sys
import types
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import deep_view_shots as dv  # noqa: E402

BASE = {"MC_GFX_BIOME_ATMOSPHERE": "1", "MC_GFX_ATMOS_PARTICLES": "off", "MC_ATMOS_SEED": "1"}


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--exe", required=True)
    ap.add_argument("--main-exe", default="")
    ap.add_argument("--scene", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--render-distance", type=int, default=12)
    ap.add_argument("--width", type=int, default=1280)
    ap.add_argument("--height", type=int, default=720)
    ap.add_argument("--warm", type=int, default=500)
    ap.add_argument("--timeout", type=int, default=600)
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    scene = Path(a.scene)
    eyes = {}
    for line in (scene / "scene.txt").read_text().splitlines():
        f = line.split()
        if len(f) == 4 and f[0] in ("a", "border", "b", "deep"):
            x, y, z = (float(v) for v in f[1:])
            eyes[f[0]] = (x, y, z) if f[0] == "deep" else (x + 0.5, y, z + 0.5)

    def ns(world, exe):
        return types.SimpleNamespace(world=str(scene / world), exe=exe, render_distance=a.render_distance, warm=a.warm, out=a.out, width=a.width,
                                     height=a.height, timeout=a.timeout)

    jobs = []
    jobs.append(("a-off", ns("world_pack", a.exe), {**BASE, "MC_GFX_ATMOS_FOG": "off"}, eyes["a"], -90.0, 2.0))
    for name in ("a", "border", "b"):
        jobs.append((name, ns("world_pack", a.exe), dict(BASE), eyes[name], -90.0, 2.0))
    jobs.append(("deep-plain", ns("world", a.exe), dict(BASE), eyes["deep"], -90.0, 0.0))
    jobs.append(("deep-pack", ns("world_deep", a.exe), dict(BASE), eyes["deep"], -90.0, 0.0))
    jobs.append(("ident-branch", ns("world", a.exe), dict(BASE), eyes["a"], -90.0, 2.0))
    if a.main_exe:
        jobs.append(("ident-main", ns("world", a.main_exe), dict(BASE), eyes["a"], -90.0, 2.0))
    ok = True
    for i, (name, n, env, (x, y, z), yaw, pitch) in enumerate(jobs):
        if a.only and a.only not in name:
            continue
        ok &= dv.run_one(n, name, env, x, y, z, yaw, pitch, f"af{i}")
    out = Path(a.out)
    if (out / "ident-branch.png").exists() and (out / "ident-main.png").exists():
        h = [hashlib.sha256((out / f"ident-{s}.png").read_bytes()).hexdigest() for s in ("branch", "main")]
        print("identical" if h[0] == h[1] else f"DIFFERENT {h[0][:12]} {h[1][:12]}")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
