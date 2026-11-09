"""CULL-FARM: the table of cull_farm.sh's spots - means over the measured window (the last MEASURE ticks of each session, by wall time).

    python3 -I tools/scripts/cull_farm_sum.py OUT_DIR [MEASURE_TICKS=400]
"""
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from farm_repro_sum import rows_of, window  # noqa: E402

SPOTS = ["away", "hidden", "hidden_churn", "hidden_walk", "hidden_turn", "visible"]
COLS = ["n", "wall", "cpu_total", "world", "cull", "terrain", "entities", "l_blockent", "#be_cand", "#be_proofs", "#be_skipped", "#be_dry", "#be_drawn",
        "#ent_proofs", "#be_pending", "#ent_pending", "#cull_worker_proofs", "#cull_ns_begin", "#cull_ns_get", "#cull_ns_ask", "#cull_ns_note", "#cull_ns_end", "#ent_skipped", "#ent_other", "#occ_tested", "#hang_drawn", "#hang_skipped"]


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
    print("spot          " + " ".join(f"{c[:11]:>11}" for c in COLS))
    for s, t in table.items():
        print(f"{s:<13} " + " ".join(f"{t.get(c, 0.0):>11.3f}" for c in COLS))
    other = sorted({k for t in table.values() for k in t} - set(COLS))
    print("\nother spans / counters (mean per frame)")
    print("name                    " + " ".join(f"{s[:12]:>12}" for s in table))
    for k in other:
        print(f"{k:<23} " + " ".join(f"{table[s].get(k, 0.0):>12.3f}" for s in table))


if __name__ == "__main__":
    main()
