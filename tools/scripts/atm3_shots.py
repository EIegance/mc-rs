"""Screenshots of the biome atmosphere's Simple fog (ATM-3; docs/decisions/pending/atm-3.md).

    python -I tools/scripts/atm3_shots.py --exe EXE --scene SCENE_DIR --out DIR [--main-exe MAIN_EXE] [--only SUBSTR]

SCENE_DIR is what `crates/mc-server/tests/atmos_fog_scene.rs` wrote (`WG_AF_SCENE_DIR`): `world` (no pack, spawn at the border), `world_deep0` (no pack, spawn at the tunnel), `world_pack` (a fog-only profile on the
border's biome A), `world_deep` (the profile on the Deep tunnel's biome) and `scene.txt` (the eyes). Every picture is one client run through the bench path (the eye pinned) on
the PC's GPU in the background (bgproc: no focus), the master `biome_atmosphere` on, the atmosphere's particles off, the fog tier at its default:
  a-off / a / border / b      in A with the setting `atmos_fog=off` (the game's own fog), then in A, on the border and in B with the haze, all looking at B
  deep-plain-97 / deep-pack-97 (and -1001 for y -100.1)   the Deep tunnel without and with the profile
  ident-branch / ident-main / ident-main2   the world without a pack (a master on, nothing to draw) with this build and twice with `--main-exe`: the same bytes
                              (the second main run says whether two runs of one build match at all)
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
    ap.add_argument("--only", default="", help="comma-separated picture names to make (default all)")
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
    for dy in ("97", "1001"):
        # (the tunnel's eye heights: -97, and -100.1 just under where the void fog begins)
        deep = (eyes["deep"][0], -float(dy) / (10.0 if dy == "1001" else 1.0), eyes["deep"][2])
        jobs.append((f"deep-plain-{dy}", ns("world_deep0", a.exe), dict(BASE), deep, -90.0, 0.0))
        jobs.append((f"deep-pack-{dy}", ns("world_deep", a.exe), dict(BASE), deep, -90.0, 0.0))
    jobs.append(("ident-branch", ns("world", a.exe), dict(BASE), eyes["a"], -90.0, 2.0))
    if a.main_exe:
        jobs.append(("ident-main", ns("world", a.main_exe), dict(BASE), eyes["a"], -90.0, 2.0))
        jobs.append(("ident-main2", ns("world", a.main_exe), dict(BASE), eyes["a"], -90.0, 2.0))
    ok = True
    for i, (name, n, env, (x, y, z), yaw, pitch) in enumerate(jobs):
        if a.only and name not in a.only.split(","):
            continue
        ok &= dv.run_one(n, name, env, x, y, z, yaw, pitch, f"af{i}")
    out = Path(a.out)
    names = ("branch", "main", "main2")
    if all((out / f"ident-{n}.png").exists() for n in names):
        h = [hashlib.sha256((out / f"ident-{n}.png").read_bytes()).hexdigest() for n in names]
        print("branch == main:", h[0] == h[1], "| main == main again (the baseline):", h[1] == h[2])
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
