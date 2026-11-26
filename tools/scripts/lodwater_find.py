"""LOD water rig (lod-water-0721): find cameras on the bench world that look across a lake / sea whose water colour changes between two biomes.

The rig's water tint (`MC_LODWATER_BIOME=1`, a hack kept out of the tip) is `[4040FF, FFFFFF, 40FFA0, FF9090][biome & 3]` (swamp: vanilla's E0FFAE), so every pair of
neighbouring biomes with another `biome & 3` is a water colour border. A candidate is a camera `HIGH` blocks above the sea looking along one of 8 headings: the water ahead
is continuous from `D0` to `D1` blocks and the colour changes in `B0 .. B1` (where the real chunks end and the distant terrain starts at the rig's view distances).

    python -I tools/scripts/lodwater_find.py find --world <saves/bench> --spawn X Z [--radius 512] [--out spots.json] [--top 6]
    python -I tools/scripts/lodwater_find.py selftest
"""
import argparse
import json
import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import lod_spots as sp  # noqa: E402

RIG = [0x4040FF, 0xFFFFFF, 0x40FFA0, 0xFF9090]
HIGH = 30.0
D0, D1 = 16, 288
B0, B1 = 70, 250


def tint(biome):
    """The rig's water tint of a biome id."""
    return 0xE0FFAE if biome == 6 else RIG[biome & 3]


def ray_info(col, x, z, yaw, step=4):
    """(water share of the ray, [distances of the colour changes]) from D0 to D1 along a heading; None where the ray leaves the saved world."""
    dx, dz = sp._dir(yaw)
    water, n, changes, last = 0, 0, [], None
    for d in range(D0, D1 + 1, step):
        c = col(int(math.floor(x + dx * d)), int(math.floor(z + dz * d)))
        if c is None:
            return None
        biome, top, ground, depth = c
        n += 1
        if depth > 0:
            water += 1
            t = tint(biome)
            if last is not None and t != last:
                changes.append(d)
            last = t
    return water / n, changes


def find(world, spawn, radius=512, step=16, top=6):
    an = sp.Anvil(world)
    out = []
    for gx in range(int(spawn[0]) - radius, int(spawn[0]) + radius + 1, step):
        for gz in range(int(spawn[1]) - radius, int(spawn[1]) + radius + 1, step):
            c = an.column(gx, gz)
            if c is None or c[3] == 0:
                continue  # (the camera stands over water)
            for yaw in sp.YAWS:
                info = ray_info(an.column, gx + 0.5, gz + 0.5, yaw)
                if info is None:
                    continue
                share, changes = info
                inside = [d for d in changes if B0 <= d <= B1]
                if share >= 0.97 and inside:
                    out.append((len(inside), share, gx + 0.5, gz + 0.5, yaw, inside))
    out.sort(key=lambda r: (-min(r[0], 2), -r[1]))
    return out[:top]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd", choices=["find", "selftest"])
    ap.add_argument("--world")
    ap.add_argument("--spawn", nargs=2, type=float)
    ap.add_argument("--radius", type=int, default=512)
    ap.add_argument("--out")
    ap.add_argument("--top", type=int, default=6)
    a = ap.parse_args()
    if a.cmd == "selftest":
        col = lambda x, z: (0 if x < 100 else 1, 9, 50, 5)  # noqa: E731  a lake with a border at x = 100
        info = ray_info(col, 0.5, 0.5, -90.0)  # heading +x
        assert info and info[0] == 1.0 and len(info[1]) == 1 and 96 <= info[1][0] <= 104, info
        assert tint(6) == 0xE0FFAE and tint(4) == tint(0)
        print("selftest ok")
        return
    res = find(a.world, a.spawn, a.radius, top=a.top)
    spots = {}
    for i, (n, share, x, z, yaw, ch) in enumerate(res):
        name = f"W{i}"
        spots[name] = {"x": x, "y": 63 + HIGH, "z": z, "yaw": yaw, "pitch": 12.0, "zoom": 0, "changes": ch}
        print(name, spots[name], f"water {share:.2f}")
    if a.out:
        Path(a.out).write_text(json.dumps(spots, indent=1))


if __name__ == "__main__":
    main()
