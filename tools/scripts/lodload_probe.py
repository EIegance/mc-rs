"""lodload_probe.py: what the saved bench world has at columns along a heading from a point: biome id, top block id (78 = snow layer, 79 = ice), cold share.
    python -I tools/scripts/lodload_probe.py X Z YAW [D0 D1 STEP]
(a probe for the lod-loadin snow check, 2026-11-19)"""
import site
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.append(site.getusersitepackages())
import math  # noqa: E402

import lod_spots as sp  # noqa: E402

W = Path("D:/mc-offload/scratch/stress/rdx/world80")
x0, z0, yaw = float(sys.argv[1]), float(sys.argv[2]), float(sys.argv[3])
d0, d1, step = (int(v) for v in (sys.argv[4:7] if len(sys.argv) >= 7 else (150, 520, 8)))
an = sp.Anvil(W)
r = math.radians(yaw)
dx, dz = -math.sin(r), math.cos(r)
rows = {}
for off in (-120, -60, 0, 60, 120):
    for d in range(d0, d1, step):
        x = int(x0 + dx * d + (-dz) * off)
        z = int(z0 + dz * d + dx * off)
        ch = an.chunk(x >> 4, z >> 4)
        if ch is None:
            continue
        lx, lz = x & 15, z & 15
        biome = ch["biomes"][lz * 16 + lx]
        top, y = 0, 0
        for sy in sorted(ch["secs"], reverse=True):
            bl = ch["secs"][sy]
            found = False
            for ly in range(15, -1, -1):
                b = bl[(ly << 8) | (lz << 4) | lx]
                if b != 0:
                    top, y, found = b, sy * 16 + ly, True
                    break
            if found:
                break
        k = (biome, top == 78, top == 79)
        rows.setdefault(biome, [0, 0, 0, []])
        rows[biome][0] += 1
        rows[biome][1] += top == 78
        rows[biome][2] += top == 79
        if len(rows[biome][3]) < 3:
            rows[biome][3].append((x, z, top, y))
for b, (n, snow, ice, ex) in sorted(rows.items()):
    print(f"biome {b}: {n} columns, top=snow layer {snow}, top=ice {ice}, examples {ex}")
