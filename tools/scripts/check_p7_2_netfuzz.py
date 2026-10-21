"""P7-2 (reopened 2026-10-21): the randomised placement fuzz of check_p7_2_fuzz.py on a DEDICATED server (`mc_serve` on loopback) behind the latency
proxy, the ORIGINAL client (NetShot) against the Rust client, the same random schedule and the same delay for both - the setting the playtest reports
(a local server, only the Rust client weird). Not tick for tick (two processes with a network between): per seed and delay the two clients' summaries
(check_p7_2_net.py `summarize`: server setbacks "teleported back", "moved wrongly", position jumps, the held stack's course, stretches of held keys with
a body that does not move, the end position and column) are compared, and the Rust client's log and flight recorder are searched for panics.

    python -I tools/scripts/check_p7_2_netfuzz.py --seeds 1-12 [--delays 0,50,100] [--jobs 3] [--no-build] [--shaped]

A seed FAILS when the clients differ in setbacks / "moved wrongly" / jumps, when the Rust client's longest stuck stretch is more than 6 ticks longer than
the original's, when the end positions are more than 1.5 blocks apart (a race can move them a little), or when the Rust client logged a panic /
"Not ported" / crash report. `--shaped` also holds fences, slabs and stairs (their placement test reads mutated block bounds: see check_p7_2_fuzz.py).
Output: one summary line per run (also in run/p72/netfuzz-summary.txt); the logs of every run stay in run/p72/<case>-<delay>-<client>/.
"""
import argparse
import concurrent.futures as cf
import math
import os
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_p7_2_fuzz as fz  # noqa: E402
import check_p7_2_net as net  # noqa: E402

h = net.h
ROOT = net.ROOT
BAD = re.compile(r"Not ported|panicked|\[client\] DEAD|Failed to handle packet|Internal server error", re.I)


def run(job):
    case, delay, client = job
    r = net.run_one(case, delay, 5.0 if delay else 0.0, client)
    work = net.RUN / f"{case}-{delay}-{client}"
    bad = []
    if client == "rust":
        try:
            text = (work / "client.log").read_text(encoding="utf-8", errors="replace")
        except OSError:
            text = ""
        bad = sorted({m.group(0) for m in BAD.finditer(text)})
        flights = list((work / "game" / "flight-recorder").glob("*.txt")) if (work / "game" / "flight-recorder").is_dir() else []
        if flights:
            bad.append(f"flight recorder files: {[f.name for f in flights]}")
    try:
        server = (work / "server.log").read_text(encoding="utf-8", errors="replace")
        bad_server = sorted({m.group(0) for m in re.finditer(r"Failed to handle packet|Internal server error|panicked", server)})
    except OSError:
        bad_server = []
    r["bad"] = bad
    r["bad_server"] = bad_server
    return job, r


def verdict(o, r):
    why = []
    if "error" in o or "error" in r:
        return [f"run error: original {o.get('error', 'ok')[:120]} / rust {r.get('error', 'ok')[:120]}"]
    for k in ("setbacks", "wrongly", "jumps"):
        if o[k] != r[k]:
            why.append(f"{k}: original {o[k]} rust {r[k]}")
    if r["stuck_run"] > o["stuck_run"] + 6:
        why.append(f"stuck stretch: original {o['stuck_run']} rust {r['stuck_run']}")
    try:
        d = math.dist([float(v) for v in o["end"]], [float(v) for v in r["end"]])
        if d > 1.5:
            why.append(f"end position {d:.2f} blocks apart: original {o['end']} rust {r['end']}")
    except (TypeError, ValueError):
        why.append(f"no end position: original {o['end']} rust {r['end']}")
    if r["bad"]:
        why.append(f"rust log: {r['bad']}")
    if r["bad_server"] or o["bad_server"]:
        why.append(f"server log: {r['bad_server'] or o['bad_server']}")
    if not r["finished"] or not o["finished"]:
        why.append(f"unfinished: original {o['finished']} rust {r['finished']}")
    return why


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--seeds", default="1-6")
    ap.add_argument("--ticks", type=int, default=200)
    ap.add_argument("--delays", default="0,50,100")
    ap.add_argument("--jobs", type=int, default=3)
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--shaped", action="store_true")
    a = ap.parse_args()
    if a.shaped:
        fz.ITEMS.update({"slab": 44, "stairs": 67, "fence": 85})
    if not a.no_build:
        import testpar
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "mc-server"], cwd=ROOT, env=env, check=True)
    net.RUN.mkdir(parents=True, exist_ok=True)
    # (the hidden desktop is made on first use: created here, because two threads making it at once make one of them fail with "access denied")
    if os.name == "nt":
        net.bgproc._desktop()
    names = []
    for s in fz.parse_seeds(a.seeds):
        name = f"fz{s}"
        h.CASES[name] = fz.schedule(s, a.ticks)
        names.append(name)
    delays = [int(d) for d in a.delays.split(",")]
    net._CP.append(net.screens.compile_shot())
    # (NetShot's desktop and the world files: built once before the threads start)
    for w in {h.CASES[n][0] for n in names}:
        net.world_dir(w)
    jobs = [(n, d, c) for n in names for d in delays for c in ("original", "rust")]
    results = {}
    with cf.ThreadPoolExecutor(max_workers=a.jobs) as ex:
        for job, r in ex.map(run, jobs):
            results[job] = r
            line = " ".join(f"{k}={v}" for k, v in r.items())
            print(line, flush=True)
            with open(net.RUN / "netfuzz-summary.txt", "a", encoding="utf-8") as f:
                f.write(line + "\n")
    bad = []
    for n in names:
        for d in delays:
            why = verdict(results[(n, d, "original")], results[(n, d, "rust")])
            if why:
                bad.append(f"{n}@{d}ms")
                print(f"FAIL {n} @ {d} ms: " + "; ".join(why), flush=True)
    if bad:
        print(f"P7-2 NETFUZZ: {len(bad)} of {len(names) * len(delays)} differ: {', '.join(bad)}")
        return 1
    print(f"P7-2 netfuzz: {len(names)} seeds x delays {delays}: the two clients behave the same")
    return 0


if __name__ == "__main__":
    sys.exit(main())
