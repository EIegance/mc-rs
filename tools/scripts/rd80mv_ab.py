"""rd80mv_ab.py - the A/B of RD80-MOVE (twin translucent list, per-sprite anim lists, due-time tsort): one client exe, two sides.

    python -I tools/scripts/rd80mv_ab.py --exe EXE --out JSON [--rounds 3] [--scenarios far80d,farwalk80d,farfast80d] [--shots DIR]

A = MC_CP3_OFF=twinlist,animfast,tsortdue (the five savings put back, as before the slice), B = the default; the same exe, so the code is the same.
Interleaved A B rounds of stress.py's dedicated-server scenarios (view 20, far ring to 80); prints the main-thread ms, p99 and the spans the slice changes
Needs stress.py's world80 (MC_RDX_DIR) and MC_SERVE_EXE.
"""
import argparse
import json
import statistics
import sys
import os
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import stress  # noqa: E402
import chunk_insert_bench as cb  # noqa: E402
from rd80_mem_ab import png_diff  # noqa: E402

SIDES = {"A": {"MC_CP3_OFF": "twinlist,animfast,tsortdue,tlistbits,spawnclean"}, "B": {}}
SHOW = ("l_water", "t_render", "t_list", "t_wsort", "anim_catchup", "tsort", "terrain", "cull", "l_blockent", "be_all", "be_occ", "be_shapes", "be_spawn", "ticks")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True, type=Path)
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--scenarios", default="far80d,farwalk80d,farfast80d")
    ap.add_argument("--shots", type=Path)
    ap.add_argument("--out", type=Path, required=True)
    a = ap.parse_args()
    size = (1920, 1080)
    result = {"A": {}, "B": {}, "shots": {}}
    for name in a.scenarios.split(","):
        wdir, meta = stress.ensure_world(stress.CLIENT[name]["world"])
        for side in result.keys() - {"shots"}:
            result[side][name] = []
        for rnd in range(a.rounds):
            for side in ("A", "B"):
                os.environ.pop("MC_CP3_OFF", None)
                os.environ.update(SIDES[side])
                busy = cb.wait_idle(120)
                st = stress.run_scenario(a.exe, side, name, rnd, wdir, meta, size, busy, a.shots if rnd == 0 else None)
                os.environ.pop("MC_CP3_OFF", None)
                if not st:
                    print(f"{name} round {rnd} {side}: no result", flush=True)
                    continue
                st["other_clients"] = busy
                result[side][name].append(st)
                sp = "  ".join(f"{n} {st.get('sp_' + n, 0):.3f}({st.get('spmax_' + n, 0):.1f})" for n in SHOW)
                print(f"{name} round {rnd} {side}: main {st['main_ms']:.2f} ms  p99 {st['main_p99']:.1f}  max {st['main_max']:.1f}  fps {st['fps']:.0f}  rt work {st.get('rt_work', 0):.2f}  gpu {st.get('gpu_ms', 0):.2f}  (other clients {busy})\n    {sp}", flush=True)
                a.out.write_text(json.dumps(result, indent=1), encoding="utf-8")
        if a.shots:
            pa, pb = a.shots / f"A-{name}.png", a.shots / f"B-{name}.png"
            if pa.exists() and pb.exists():
                result["shots"][name] = png_diff(pa, pb)
                print(name, "A vs B pixels (differ, total, max channel):", result["shots"][name], flush=True)
        for n in ("main_ms", "main_p99", "main_max", "over8", "rt_work", "gpu_ms", "fps", "low1") + tuple("sp_" + s for s in SHOW):
            print(f"  {name} {n}: A {statistics.median(r[n] for r in result['A'][name] if n in r):.3f}  B {statistics.median(r[n] for r in result['B'][name] if n in r):.3f}" if result["A"][name] and result["B"][name] else "", flush=True)
    a.out.write_text(json.dumps(result, indent=1), encoding="utf-8")


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    main()
