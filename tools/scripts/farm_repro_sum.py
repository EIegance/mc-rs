"""PERF-ENT-FARM: the table of farm_repro.sh's spots - means over the measured window (the last MEASURE ticks of each session, by wall time).

    python3 -I tools/scripts/farm_repro_sum.py OUT_DIR [MEASURE_TICKS=400]
"""
import sys
from pathlib import Path

SPOTS = ["plains", "buried", "buried_away", "hidden_far", "hidden_near", "sealed_above", "open_hidden", "open_visible"]
NAMED = ["cull", "terrain", "entities", "particles"]


def rows_of(path):
    lines = Path(path).read_text(encoding="utf-8", errors="replace").splitlines()
    ni = next(i for i, l in enumerate(lines) if l.startswith("names "))
    names = lines[ni].split()[1:]
    rows = []
    for l in lines[ni + 1:]:
        p = l.split()
        if len(p) < 2:
            continue
        v = p[2:] + ["0"] * (len(names) - len(p[2:]))
        rows.append((float(p[1]), dict(zip(names, map(float, v)))))
    return rows


def window(rows, measure_ticks):
    # the last frames that fit in the measured ticks (less a second at both ends: the lookat and the quit)
    budget = (measure_ticks / 20.0 - 2.0) * 1000.0
    out, t = [], 0.0
    for w, c in reversed(rows[:-30]):
        t += w
        if t > budget:
            break
        out.append(c | {"wall": w})
    return out


def main():
    out = Path(sys.argv[1])
    measure = int(sys.argv[2]) if len(sys.argv) > 2 else 400
    table = {}
    for s in SPOTS:
        f = out / s / "frames.txt"
        if not f.exists():
            print(f"{s}: no frames")
            continue
        win = window(rows_of(f), measure)
        if not win:
            print(f"{s}: empty window")
            continue
        keys = sorted({k for r in win for k in r})
        table[s] = {k: sum(r.get(k, 0.0) for r in win) / len(win) for k in keys} | {"n": len(win)}
    if not table:
        return
    cols = ["n", "wall", "cpu_total", "world", *NAMED, "unnamed", "#occ_tested", "#occ_culled", "#entgraph_tested", "#entgraph_culled"]
    for t in table.values():
        t["unnamed"] = t.get("world", 0.0) - sum(t.get(k, 0.0) for k in NAMED)
    print("spot          " + " ".join(f"{c[:11]:>11}" for c in cols))
    for s, t in table.items():
        print(f"{s:<13} " + " ".join(f"{t.get(c, 0.0):>11.3f}" for c in cols))
    laps = sorted({k for t in table.values() for k in t if k.startswith("l_") or k in ("dynlight", "block_entities")})
    print("\nlaps (ms per frame, mean)")
    print("lap           " + " ".join(f"{s[:12]:>12}" for s in table))
    for k in laps:
        print(f"{k:<13} " + " ".join(f"{table[s].get(k, 0.0):>12.3f}" for s in table))
    other = sorted({k for t in table.values() for k in t} - set(cols) - set(laps))
    print("\nother spans / counters")
    for k in other:
        print(f"{k:<22} " + " ".join(f"{table[s].get(k, 0.0):>12.3f}" for s in table))


if __name__ == "__main__":
    main()
