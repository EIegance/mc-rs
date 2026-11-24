"""VOX places P3/P4 pictures: a festival at a bell hung between houses with 20 villagers on the seats of the places service (and the same crowd 1300 ticks later, after the
triggered moves), drawn from positions the server simulation gave.

The simulation test `places_p34_probe_positions` (mc-core, vox, places_p34_tests.rs) is inert unless the marker file `crates/mc-core/.places_probe` exists (never committed);
with it the test fails on purpose and prints `PROBE {json}` in its panic message:

    python -I tools/scripts/voxplaces_p34_shots.py --exe mc-client.exe --probe festival.json --tag p34 --out OUTDIR

The scene world is the lane of `voxplaces_shots.py`. The villagers are frozen scene entities at the simulated places and yaws. Runs through bgproc (a background window,
one PC game session at a time, low power by the gate's default).
"""
import argparse
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
sys.path.insert(0, str(HERE.parents[1] / "tools" / "screens"))
import voxlife_shots as vl  # noqa: E402
import voxplaces_shots as vp  # noqa: E402

OX, OZ = vl.OX, vl.OZ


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
        # straight down over the lane, and along the lane from its east end (noon: the festival's own hours)
        "festival_top": ("gather", (OX + 0.5, 26.0, OZ + 1.0, 0, 89, 6000)),
        "festival_along": ("gather", (OX + 24.0, 8.5, OZ + 0.5, 90, 18, 6000)),
        "later_top": ("meal", (OX + 0.5, 26.0, OZ + 1.0, 0, 89, 6000)),
    }
    for key, (rows_key, cam) in cams.items():
        lines = vl.entity_lines(d[rows_key], lambda n: 5 if n % 5 == 4 else 1)
        vl.shoot(a, key, vp.lane_world(), lines, cam)
        print(key, "phases", d[rows_key + "_phases"])


if __name__ == "__main__":
    main()
