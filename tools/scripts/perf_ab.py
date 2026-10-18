"""Slice Q19: interleaved A/B/C... rounds of perf_bench.py runs (this machine is shared: only medians of alternating runs mean anything).

    python -I tools/scripts/perf_ab.py --rounds 3 [--view 10 --render 0 --warm 700 --spin 100 --fly 400] LABEL=client:exe[:KEY=VAL,KEY=VAL] ...

`client` is `rust` or `vanilla` (then `exe` is `-`). Prints per label the median of the rounds for the spin and fly phases: average fps,
1 % low fps, p50 / p99 frame ms, main thread CPU ms per frame.
"""
import argparse
import re
import statistics
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent


def one(label, rnd, spec, a):
    parts = spec.split(":", 2)
    client, exe = parts[0], parts[1]
    envs = parts[2] if len(parts) > 2 else ""
    cmd = [sys.executable, "-I", str(HERE / "perf_bench.py"), "run", client, "--tag", f"ab-{label}-{rnd}", "--view", str(a.view), "--render", str(a.render),
           "--warm", str(a.warm), "--spin", str(a.spin), "--fly", str(a.fly), "--timeout", "500"]
    if client == "rust" and exe != "-":
        cmd += ["--exe", exe]
    for kv in filter(None, envs.split(",")):
        cmd += ["--env", kv]
    out = subprocess.run(cmd, capture_output=True, text=True).stdout
    res = {}
    for line in out.splitlines():
        m = re.match(r"(spin|fly)\s+(\d+)\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)\s+([\d.]+)", line)
        if m:
            res[m.group(1)] = dict(fps=float(m.group(3)), low=float(m.group(4)), p50=float(m.group(5)), p99=float(m.group(7)), cpu=float(m.group(10)))
    if "fly" not in res:
        print(out[-1500:])
    return res


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--view", type=int, default=10)
    ap.add_argument("--render", type=int, default=0)
    ap.add_argument("--warm", type=int, default=700)
    ap.add_argument("--spin", type=int, default=100)
    ap.add_argument("--fly", type=int, default=400)
    ap.add_argument("specs", nargs="+")
    a = ap.parse_args()
    runs = {}
    for rnd in range(a.rounds):
        for s in a.specs:
            label, spec = s.split("=", 1)
            r = one(label, rnd, spec, a)
            runs.setdefault(label, []).append(r)
            print(f"  round {rnd} {label}: " + ", ".join(f"{p} {r[p]['fps']:.0f} fps" for p in r), flush=True)
    for phase in ("spin", "fly"):
        print(f"{phase}: view {a.view} render {a.render}")
        print(f"  {'label':14} {'avg fps':>8} {'1% low':>7} {'p50 ms':>7} {'p99 ms':>7} {'cpu ms':>7}   fps per round")
        for label, rs in runs.items():
            rs = [r[phase] for r in rs if phase in r]
            if not rs:
                continue
            med = lambda k: statistics.median(r[k] for r in rs)
            print(f"  {label:14} {med('fps'):8.1f} {med('low'):7.1f} {med('p50'):7.2f} {med('p99'):7.2f} {med('cpu'):7.2f}   {[round(r['fps']) for r in rs]}")


main()
