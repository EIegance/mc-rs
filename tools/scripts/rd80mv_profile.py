"""rd80mv_profile.py - RD80-MOVE: every frame-log column (mean over the scenario's window) of stress.py's RD 80 scenarios, one exe.

    python -I tools/scripts/rd80mv_profile.py --exe EXE --scenarios far80d,farwalk80d,farfast80d [--env K=V ...] [--top 45]
Needs MC_RDX_DIR (world80), MC_SERVE_EXE, MC_STRESS_DIR.
"""
import argparse
import os
import statistics
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import stress  # noqa: E402
import chunk_insert_bench as cb  # noqa: E402

KEEP = {}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", required=True, type=Path)
    ap.add_argument("--scenarios", default="far80d,farwalk80d,farfast80d")
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--top", type=int, default=50)
    a = ap.parse_args()
    for kv in a.env:
        k, v = kv.split("=", 1)
        os.environ[k] = v
    orig = stress.frame_stats

    def spy(rows, w0, w1):
        KEEP["rows"] = [(w, c) for w, c in rows if w0 <= c.get("#bt", 0) <= w1]
        return orig(rows, w0, w1)

    stress.frame_stats = spy
    for name in a.scenarios.split(","):
        wdir, meta = stress.ensure_world(stress.CLIENT[name]["world"])
        busy = cb.wait_idle(120)
        st = stress.run_scenario(a.exe, "P", name, 0, wdir, meta, (1920, 1080), busy, None)
        if not st:
            print(name, "no result")
            continue
        rows = KEEP["rows"]
        names = sorted({k for _, c in rows for k in c})
        means = {k: statistics.mean(c.get(k, 0.0) for _, c in rows) for k in names}
        print(f"== {name}: frames {len(rows)} main {st['main_ms']:.2f} p99 {st['main_p99']:.1f} rt_work {st['rt_work']:.2f} gpu {st['gpu_ms']:.2f} (other clients {busy})")
        ms = sorted(((v, k) for k, v in means.items() if not k.startswith("#") and v > 0.004), reverse=True)
        print("  ms :", "  ".join(f"{k} {v:.3f}" for v, k in ms[: a.top]))
        cs = sorted(((v, k) for k, v in means.items() if k.startswith("#") and v > 0.0), reverse=True)
        print("  cnt:", "  ".join(f"{k} {v:.1f}" for v, k in cs[: a.top]))
        sys.stdout.flush()


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()
    main()
