"""VOX places pictures (slice P1): a crowd at a bell hung between houses (the gathering) and the meal at the bell's chest, drawn from positions the server simulation gave.

The simulation test `places_probe_positions` (mc-core, vox) is inert unless the marker file `crates/mc-core/.places_probe` exists (never committed); with it the test
fails on purpose and prints `PROBE {json}` in its panic message:

    python -I tools/scripts/voxplaces_shots.py --exe mc-client.exe --probe places.json --tag after --out OUTDIR

The scene world mirrors the test's: the lane between two rows of houses, the bell hung from a beam on a post, the chest. The villagers are frozen scene entities at the
simulated places and yaws. Runs through bgproc (a background window, one PC game session at a time).
"""
import argparse
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parents[1] / "tools" / "screens"))
import build_world as bw  # noqa: E402
import voxlife_shots as vl  # noqa: E402

OX, OZ = vl.OX, vl.OZ
# the sim's y 61 (standing) is the scene's y 4
Y0 = 4 - 61

# the houses of the test world: (x0, x1, z0, z1, hollow)
HOUSES = [(-15, -11, 2, 8, False), (-8, -4, 2, 8, True), (-1, 4, 2, 8, False), (7, 12, 2, 8, False), (-14, -10, -8, -2, False), (-7, -3, -8, -2, False), (0, 5, -8, -2, False), (8, 13, -8, -2, False)]


def lane_world():
    w = bw.World()
    for x0, x1, z0, z1, hollow in HOUSES:
        for x in range(x0, x1 + 1):
            for z in range(z0, z1 + 1):
                for y in range(61, 66):
                    wall = x in (x0, x1) or z in (z0, z1) or y == 65
                    if not hollow or wall:
                        w.set(OX + x, y + Y0, OZ + z, 4)
    # the hollow house's open doorway
    for y in (61, 62):
        w.set(OX - 6, y + Y0, OZ + 2, 0)
    # the bell hung from a beam on a post (Placing::Hung(63))
    for y in range(61, 65):
        w.set(OX + 1, y + Y0, OZ, 85)
    w.set(OX, 64 + Y0, OZ, 5)
    w.set(OX, 63 + Y0, OZ, 216, 1)
    # the bell's chest
    w.set(OX + 3, 61 + Y0, OZ + 1, 54)
    return w


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True)
    ap.add_argument("--jar", default=str(vl.ROOT / "vendor-private" / "1.6.4" / "client.jar"))
    ap.add_argument("--probe", required=True)
    ap.add_argument("--tag", required=True)
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    Path(a.out).mkdir(parents=True, exist_ok=True)
    raw = Path(a.probe).read_text(encoding="utf-8")
    d = json.loads(raw.split(" PHASES")[0])
    cams = {
        # straight down over the lane, and along the lane from its east end
        "gather_top": (OX + 0.5, 26.0, OZ + 1.0, 0, 89, 12100),
        "gather_along": (OX + 24.0, 8.5, OZ + 0.5, 90, 18, 12100),
        "meal_top": (OX + 0.5, 26.0, OZ + 1.0, 0, 89, 12100),
        "meal_along": (OX + 24.0, 8.5, OZ + 0.5, 90, 18, 12100),
    }
    for key, cam in cams.items():
        rows = d["meal" if key.startswith("meal") else "gather"]
        phases = (d["meal_phases" if key.startswith("meal") else "gather_phases"]).split(",")
        lines = vl.entity_lines(rows, lambda n: 5 if n % 5 == 4 else 1)
        vl.shoot(a, key, lane_world(), lines, cam)
        print(key, "phases", phases)


if __name__ == "__main__":
    main()
