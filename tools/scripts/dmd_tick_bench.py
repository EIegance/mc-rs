#!/usr/bin/env python3
"""dmd_tick_bench.py - the tick cost of Dynamic Mob Difficulty (DMD-8): perf_probe's busy phase, extension off vs on.

    python -I tools/scripts/dmd_tick_bench.py --probe PATH [--rounds 3] [--level 60] [--busy 1200] [--out DIR] [--report FILE]

PATH is the release perf_probe example (`cargo build --release -p mc-server --features perf-probe --example perf_probe`).
The busy phase is night, monsters and animals around a standing player, with 16 repeater clocks, for --busy ticks.
Off = the probe as it is (the vanilla path, no DmdWorld). On = `--dmd LEVEL`: the extension with its defaults, the player at
LEVEL experience levels. The arms alternate (off on, on off, ...) so both meet the same machine load. The numbers are the
tick thread's CPU time per tick (ms), read from the probe's `phase busy` line through perfbench.parse_probe; the entity
count is the probe's `entities at the end` note, so a difference in mob count (the extension changes what mobs do) shows.
"""
import argparse
import json
import re
import statistics
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

sys.path.insert(0, str(Path(__file__).resolve().parent))
import perfbench  # noqa: E402

ENTITIES_RE = re.compile(r"entities at the end (\d+)")
BOOSTED_RE = re.compile(r"dmd speed bonus on (\d+) mobs")
PARKOUR_RE = re.compile(r"dmd parkour: (\d+) jump searches, (\d+) leaps")


def run(probe, out, arm, level, busy, mobs, seed):
    # arms: "off" = the vanilla path; "on" = the extension with its defaults; "nopk" = the extension with parkour.enabled=false
    out.mkdir(parents=True, exist_ok=True)
    # both arms: the player is vulnerable and the mobs chase it (the control has the same chase work as the extension's arm)
    cmd = [str(probe), "--out", str(out), "--seed", str(seed), "--busy", str(busy), "--mobs", str(mobs), "--vulnerable",
           *(["--dmd", str(level)] if arm in ("on", "nopk") else []), *(["--no-parkour"] if arm == "nopk" else []), "busy"]
    p = bgproc.run_game(cmd, capture_output=True, text=True)
    if p.returncode != 0:
        raise SystemExit(f"[dmd_tick_bench] the probe failed ({p.returncode}) for {arm}:\n{p.stderr[-2000:]}")
    if "stopped at busy tick" in p.stdout:
        raise SystemExit(f"[dmd_tick_bench] the busy phase stopped early ({arm}):\n{p.stdout[-1500:]}")
    ph = perfbench.parse_probe(p.stdout)["phases"]["busy"]
    m = ENTITIES_RE.search(p.stdout)
    b = BOOSTED_RE.search(p.stdout)
    k = PARKOUR_RE.search(p.stdout)
    return {"mean": ph["mean"], "median": ph["median"], "p95": ph["p95"], "ticks": ph["ticks"],
            "entities": int(m.group(1)) if m else None, "boosted": int(b.group(1)) if b else None,
            "searches": int(k.group(1)) if k else None, "leaps": int(k.group(2)) if k else None}


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--probe", required=True, help="the release perf_probe binary")
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--level", type=int, default=60, help="the standing player's experience level in the on arm")
    ap.add_argument("--busy", type=int, default=1200, help="busy ticks per run")
    ap.add_argument("--mobs", type=int, default=60, help="zombies and skeletons placed around the player, both arms")
    ap.add_argument("--seed", type=int, default=7, help="world seed (3 spawns in water: no mob chases there)")
    ap.add_argument("--parkour-ab", action="store_true", help="compare the extension with parkour off (nopk) against on, instead of off against on")
    ap.add_argument("--out", default="dmd-tick-bench", help="working directory of the probe runs")
    ap.add_argument("--report", help="write the rows and the medians as JSON here")
    a = ap.parse_args(argv)
    rows = []
    base = "nopk" if a.parkour_ab else "off"
    for r in range(a.rounds):
        for arm in ([base, "on"] if r % 2 == 0 else ["on", base]):
            res = run(Path(a.probe), Path(a.out) / f"{arm}-{r + 1}", arm, a.level, a.busy, a.mobs, a.seed)
            rows.append({"round": r + 1, "arm": arm, **res})
            print(f"round {r + 1} {arm:3}  tick cpu ms: mean {res['mean']:7.3f}  median {res['median']:7.3f}  "
                  f"p95 {res['p95']:7.3f}  entities {res['entities']}  mobs with the speed bonus {res['boosted']}  "
                  f"parkour searches {res['searches']} leaps {res['leaps']}", flush=True)
    med = {}
    for arm in (base, "on"):
        xs = [x for x in rows if x["arm"] == arm]
        ents = [x["entities"] for x in xs if x["entities"] is not None]
        med[arm] = {k: statistics.median(x[k] for x in xs) for k in ("mean", "median", "p95")}
        med[arm]["entities"] = statistics.median(ents) if ents else None
    print(f"\nmedians over {a.rounds} rounds (level {a.level}, {a.busy} ticks):")
    for arm in (base, "on"):
        m = med[arm]
        print(f"  {arm:3}  mean {m['mean']:7.3f} ms  median {m['median']:7.3f} ms  p95 {m['p95']:7.3f} ms  entities {m['entities']}")
    ratio = med["on"]["mean"] / med[base]["mean"] if med[base]["mean"] else float("nan")
    print(f"  on / off mean tick cost: {ratio:.3f}  (+{100.0 * (ratio - 1.0):.1f} %)")
    if a.report:
        Path(a.report).write_text(json.dumps({"level": a.level, "busy": a.busy, "rounds": a.rounds, "rows": rows, "medians": med,
                                              "on_over_off_mean": ratio}, indent=1), encoding="utf-8")
    return 0


if __name__ == "__main__":
    import bgproc  # noqa: E402
    bgproc.mark_bench()  # a benchmark: exclusive PC game session (pc_gate.py)
    sys.exit(main(sys.argv[1:]))
