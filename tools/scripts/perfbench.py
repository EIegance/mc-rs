#!/usr/bin/env python3
"""perfbench.py - the server perf probe's A/B bench on Linux (docs/SERVER_PERF.md section 4, slice SPB).

Runs on the VM, in a checkout of the repo (`remote.py perf` starts it in the job's snapshot; by hand on any Linux box):

  python3 -I tools/scripts/perfbench.py [--rev A [--rev B]] [--rounds 3] [--phases crowd busy] [--out DIR]
                                        [--top 10] [--no-profile] [--report FILE] [--callgraph]

With two --rev (A = before, B = after) it checks out A, builds perf_probe, checks out B and builds it, then runs the
probe A B A B ... for --rounds rounds (interleaved, so both sides meet the same machine load). Each side then runs once
under `perf record` (cpu-clock, 999 Hz, through sudo: perf_event_paranoid is 4 on the VM) for the self shares of the
tick thread inside each phase window. Without --rev the checkout stays as it is: one side, labelled R.

The probe prints `phase`, `window` and `clock ... (thread N)` lines (perf_probe/main.rs); this script reads them, cuts
the perf samples to the windows, and prints one table of medians over the rounds, plus `--report` as JSON.
Pure parts (the parsers, hotspots, summary, table) are tested by test_perfbench.py.
"""
import argparse
import shlex
import json
import os
import re
import shutil
import statistics
import subprocess
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PROBE_DIR = "crates/mc-server/examples/perf_probe"

# Named phase lists (--scene). survey-busy = the lossless survey's server command (docs/research/PERF_SURVEY_2026-10-26.md
# section 1): `fly` first, so the crowd's 8 flyers and the explorer stay logged in when `busy` starts; the mob cap then
# counts 9 players' loaded chunks and busy reaches ~2900 entities. Busy before crowd (or alone) gives ~290 entities.
SCENES = {"survey-busy": ["fly", "crowd", "busy", "tnt"]}
DEFAULT_PHASES = ["crowd", "busy"]


def resolve_phases(scene, phases):
    """The probe phases for --scene NAME (SCENES) or --phases (default crowd busy); both at once is an error.

    >>> resolve_phases("survey-busy", None)
    ['fly', 'crowd', 'busy', 'tnt']
    >>> resolve_phases(None, None)
    ['crowd', 'busy']
    >>> resolve_phases(None, ["busy", "tnt"])
    ['busy', 'tnt']
    """
    if scene is not None:
        if phases:
            raise SystemExit("perfbench: --scene and --phases are exclusive")
        if scene not in SCENES:
            raise SystemExit(f"perfbench: unknown --scene {scene!r} (one of {', '.join(SCENES)})")
        return list(SCENES[scene])
    return list(phases or DEFAULT_PHASES)
sys.path.insert(0, str(Path(__file__).resolve().parent))

PHASE_RE = re.compile(
    r"^phase (\S+)\s+cpu\s+([\d.]+) s\s+wall\s+([\d.]+) s\s+ticks\s+(\d+)\s+tick cpu ms: mean\s+([\d.]+)"
    r"\s+median\s+([\d.]+)\s+p90\s+([\d.]+)\s+p95\s+([\d.]+)\s+p99\s+([\d.]+)\s+max\s+([\d.]+)\s*$")
# `insn NAME ticks N  total Minsn X  total Mcyc Y  ipc Z  Minsn/tick: mean .. median .. p90 .. p95 .. p99 .. max ..` (BENCH-DET)
INSN_RE = re.compile(
    r"^insn (\S+)\s+ticks\s+(\d+)\s+total Minsn\s+([\d.]+)\s+total Mcyc\s+([\d.]+)\s+ipc\s+([\d.]+)\s+Minsn/tick: mean\s+([\d.]+)"
    r"\s+median\s+([\d.]+)\s+p90\s+([\d.]+)\s+p95\s+([\d.]+)\s+p99\s+([\d.]+)\s+max\s+([\d.]+)\s*$")
WINDOW_RE = re.compile(r"^window (\S+) (\d+) (\d+)\s*$")
# the convoy phase's note (SHARED-CHUNK-PACKETS): the process's CPU split into the tick thread, the packet encryption and the other threads
CONVOY_RE = re.compile(r"process cpu ([\d.]+) s, tick thread ([\d.]+) s, encrypt ([\d.]+) s, other threads ([\d.]+) s")
THREAD_RE = re.compile(r"^clock .*\(thread (\d+)\)\s*$")
ENTITIES_RE = re.compile(r"pending block ticks \d+, entities (\d+)")
# `perf script --ns -F tid,time,ip,sym,dso`: "<tid> <sec>.<9 digits>:  <ip> <symbol> (<dso path>)"
PERF_RE = re.compile(r"^\s*(\d+)\s+(\d+)\.(\d{9}):\s+([0-9a-f]+)\s*(.*?)\s*$")
DSO_RE = re.compile(r"^(.*?)\s*\(([^()]*(?:/|\[|\.so)[^()]*)\)$")
STATS = ("mean", "median", "p90", "p95", "p99", "max", "cpu", "wall")
INSN_STATS = ("minsn", "mcyc", "ipc", "imean", "imedian", "ip90", "ip95", "ip99", "imax")


def parse_probe(text):
    """The probe's output -> {"thread": "TID" or None, "phases": {name: stats}, "windows": {name: (start_ns, end_ns)}}.

    >>> t = ("clock CLOCK_THREAD_CPUTIME_ID (thread 42)\\n"
    ...      "phase busy   cpu    3.000 s  wall    3.500 s  ticks  1200  tick cpu ms: mean  2.500 median  2.000 p90  4.000 p95  5.000 p99  6.000 max  7.000\\n"
    ...      "window busy 100 200\\n"
    ...      "       pending block ticks 3, entities 2600, chunks unloaded so far 0\\n")
    >>> r = parse_probe(t)
    >>> r["thread"], r["windows"], r["phases"]["busy"]["p95"], r["phases"]["busy"]["entities"]
    ('42', {'busy': (100, 200)}, 5.0, 2600)
    """
    out = {"thread": None, "phases": {}, "windows": {}}
    cur = None
    for line in text.splitlines():
        m = THREAD_RE.match(line)
        if m:
            out["thread"] = m.group(1)
            continue
        m = PHASE_RE.match(line)
        if m:
            cur = m.group(1)
            g = [float(x) for x in m.groups()[1:]]
            out["phases"][cur] = {"ticks": int(m.group(4)), "cpu": g[0], "wall": g[1], "mean": g[3], "median": g[4],
                                  "p90": g[5], "p95": g[6], "p99": g[7], "max": g[8], "entities": None}
            continue
        m = INSN_RE.match(line)
        if m and m.group(1) in out["phases"]:
            g = [float(x) for x in m.groups()[2:]]
            out["phases"][m.group(1)].update(minsn=g[0], mcyc=g[1], ipc=g[2], imean=g[3], imedian=g[4], ip90=g[5], ip95=g[6], ip99=g[7], imax=g[8])
            continue
        m = WINDOW_RE.match(line)
        if m:
            out["windows"][m.group(1)] = (int(m.group(2)), int(m.group(3)))
            continue
        m = ENTITIES_RE.search(line)
        if m and cur is not None and cur in out["phases"]:
            out["phases"][cur]["entities"] = int(m.group(1))
        m = CONVOY_RE.search(line)
        if m and cur is not None and cur in out["phases"]:
            out["phases"][cur].update(proc=float(m.group(1)), enc=float(m.group(3)), other=float(m.group(4)))
    return out


def perf_symbol(rest):
    """The symbol of a `perf script` line's tail: the name, or `[dso]` (libc, the kernel) where perf has no name.

    >>> perf_symbol("<mc_core::world::World>::get_block (/x/perf_probe)")
    '<mc_core::world::World>::get_block'
    >>> perf_symbol("[unknown] (/usr/lib/x86_64-linux-gnu/libc.so.6)")
    '[libc.so.6]'
    >>> perf_symbol("[unknown] ([kernel.kallsyms])")
    '[kernel.kallsyms]'
    >>> perf_symbol("")
    '[unknown]'
    """
    m = DSO_RE.match(rest)
    sym, dso = (m.group(1), m.group(2)) if m else (rest, "")
    if sym in ("", "[unknown]"):
        if not dso:
            return "[unknown]"
        name = dso.rsplit("/", 1)[-1]
        return name if name.startswith("[") else f"[{name}]"
    return sym


def parse_perf_script(text):
    """`perf script --ns -F tid,time,ip,sym,dso` lines -> [(tid, time_ns, symbol)] (CLOCK_MONOTONIC when recorded with -k).

    >>> parse_perf_script("42 399068.487743494:  5a6953 PyUnicode_InternInPlace (/x/python3)\\n"
    ...                   "42 399068.488742497:  ffff [unknown] (/usr/lib/x86_64-linux-gnu/libc.so.6)\\n")
    [(42, 399068487743494, 'PyUnicode_InternInPlace'), (42, 399068488742497, '[libc.so.6]')]
    """
    out = []
    for line in text.splitlines():
        m = PERF_RE.match(line)
        if m:
            out.append((int(m.group(1)), int(m.group(2)) * 10 ** 9 + int(m.group(3)), perf_symbol(m.group(5))))
    return out


def hotspots(samples, windows, tid, top=10):
    """Per phase window: the tick thread's sample count and its `top` symbols by self share (percent of that count).

    >>> s = [(1, 150, "a"), (1, 160, "a"), (1, 170, "b"), (2, 150, "c"), (1, 250, "d")]
    >>> hotspots(s, {"busy": (100, 200)}, 1, top=5)
    {'busy': {'samples': 3, 'top': [['a', 66.67], ['b', 33.33]]}}
    """
    out = {}
    for name, (t0, t1) in windows.items():
        c = Counter(sym for tt, t, sym in samples if tt == tid and t0 <= t <= t1)
        n = sum(c.values())
        out[name] = {"samples": n, "top": [[sym, round(100.0 * k / n, 2)] for sym, k in c.most_common(top)] if n else []}
    return out


CHAIN_HEAD_RE = re.compile(r"^\s*(\d+)\s+(\d+)\.(\d{9}):\s*$")
CHAIN_LINE_RE = re.compile(r"^\s+([0-9a-f]+)\s*(.*?)\s*$")


def parse_perf_chains(text):
    r"""`perf script --ns -F tid,time,ip,sym,dso` of a `perf record -g` run -> [(tid, time_ns, [symbols, leaf first])].

    >>> t = ("42 100.000000200:  \n\t   a1 leaf (/x/probe)\n\t   a2 caller (/x/probe)\n\n"
    ...      "42 100.000001200:  \n\t   a1 leaf (/x/probe)\n\n")
    >>> parse_perf_chains(t)
    [(42, 100000000200, ['leaf', 'caller']), (42, 100000001200, ['leaf'])]
    """
    out, cur = [], None
    for line in text.splitlines():
        m = CHAIN_HEAD_RE.match(line)
        if m:
            cur = (int(m.group(1)), int(m.group(2)) * 10 ** 9 + int(m.group(3)), [])
            out.append(cur)
            continue
        m = CHAIN_LINE_RE.match(line)
        if m and cur is not None:
            cur[2].append(perf_symbol(m.group(2)))
    return [c for c in out if c[2]]


def inclusive(chains, windows, tid, top=40):
    """Per phase window: the tick thread's samples, the `top` symbols by inclusive share (a symbol counts once per sample
    however often it recurs in the chain), the `top` by self share, and every collapsed stack (root first) with its count.

    >>> c = [(1, 150, ["b", "a"]), (1, 160, ["b", "a"]), (1, 170, ["c", "a"]), (2, 150, ["z"]), (1, 250, ["q"])]
    >>> r = inclusive(c, {"busy": (100, 200)}, 1, top=5)["busy"]
    >>> r["samples"], r["incl"], r["self"], r["stacks"][0]
    (3, [['a', 100.0], ['b', 66.67], ['c', 33.33]], [['b', 66.67], ['c', 33.33]], ['a;b', 2])
    """
    out = {}
    for name, (t0, t1) in windows.items():
        inc, own, st = Counter(), Counter(), Counter()
        n = 0
        for tt, t, chain in chains:
            if tt != tid or not (t0 <= t <= t1):
                continue
            n += 1
            own[chain[0]] += 1
            for sym in set(chain):
                inc[sym] += 1
            st[";".join(reversed(chain))] += 1

        def pct(c):
            return [[sym, round(100.0 * k / n, 2)] for sym, k in c.most_common(top)]
        out[name] = {"samples": n, "incl": pct(inc) if n else [], "self": pct(own) if n else [],
                     "stacks": [list(x) for x in st.most_common()]}
    return out


def summarise(runs):
    """runs: label -> phase -> [parse_probe phase stats, one per round]. Returns label -> phase -> the median of each
    statistic over the rounds (plus `rounds`, `ticks`, `entities` and the `mean` range, to see the noise)."""
    out = {}
    for label, phases in runs.items():
        out[label] = {}
        for name, rounds in phases.items():
            s = {k: statistics.median(r[k] for r in rounds) for k in STATS}
            means = [r["mean"] for r in rounds]
            s.update(rounds=len(rounds), ticks=rounds[-1]["ticks"], entities=rounds[-1]["entities"],
                     mean_range=[min(means), max(means)])
            if all("minsn" in r for r in rounds):  # BENCH-DET: the counters (instructions do not move with the VM's load)
                for k in INSN_STATS:
                    s[k] = statistics.median(r[k] for r in rounds)
                tot = [r["minsn"] for r in rounds]
                s["minsn_range"] = [min(tot), max(tot)]
                s["mcyc_min"] = min(r["mcyc"] for r in rounds)  # the best round: the least disturbed by the other jobs on the VM
                s["minsn_spread_pct"] = round(100.0 * (max(tot) - min(tot)) / statistics.median(tot), 3) if statistics.median(tot) else 0.0
            if all("proc" in r for r in rounds):  # the convoy phase: the whole process, the encryption, the other threads (workers)
                for k in ("proc", "enc", "other"):
                    s[k] = statistics.median(r[k] for r in rounds)
            out[label][name] = s
    return out


def gain(before, after):
    """Percent faster (positive: `after` is quicker), or None without a baseline."""
    return None if not before else 100.0 * (before - after) / before


def table(summary, labels, phases, shares=None, top=8):
    """The text report: one line per (phase, side), the gain of the second side over the first, the hotspots."""
    lines = ["phase   rev  rounds  ticks  entities  mean ms  median ms  p95 ms   cpu s   mean range ms"]
    for name in phases:
        for label in labels:
            s = summary.get(label, {}).get(name)
            if s is None:
                continue
            lines.append(f"{name:<7} {label:<4} {s['rounds']:>6} {s['ticks']:>6} {str(s['entities']):>9} {s['mean']:>8.3f} "
                         f"{s['median']:>10.3f} {s['p95']:>7.3f} {s['cpu']:>7.2f}   {s['mean_range'][0]:.3f} to {s['mean_range'][1]:.3f}")
    if any("minsn" in summary.get(label, {}).get(name, {}) for label in labels for name in phases):
        lines.append("")
        lines.append("phase   rev  Minsn/tick mean  median    p95     total Minsn  total spread %  Mcyc/tick  ipc   (user-space, tick thread; medians of the rounds)")
        for name in phases:
            for label in labels:
                s = summary.get(label, {}).get(name)
                if s is None or "minsn" not in s:
                    continue
                lines.append(f"{name:<7} {label:<4} {s['imean']:>14.4f} {s['imedian']:>7.4f} {s['ip95']:>7.4f} {s['minsn']:>14.2f} {s['minsn_spread_pct']:>14.3f} "
                             f"{s['mcyc'] / s['ticks']:>10.4f} {s['ipc']:>5.3f}")
        lines.append("")
    if any("proc" in summary.get(label, {}).get(name, {}) for label in labels for name in phases):
        lines.append("phase   rev  process cpu s  tick thread s  encrypt s  other threads s   (medians of the rounds)")
        for name in phases:
            for label in labels:
                s = summary.get(label, {}).get(name)
                if s is None or "proc" not in s:
                    continue
                lines.append(f"{name:<7} {label:<4} {s['proc']:>13.3f} {s['cpu']:>14.3f} {s['enc']:>10.3f} {s['other']:>16.3f}")
        lines.append("")
    if len(labels) == 2:
        a, b = labels
        for name in phases:
            if name in summary.get(a, {}) and name in summary.get(b, {}):
                sa, sb = summary[a][name], summary[b][name]
                lines.append(f"gain {b} over {a}, {name}: mean {gain(sa['mean'], sb['mean']):+.1f} %  "
                             f"p95 {gain(sa['p95'], sb['p95']):+.1f} %  (+ = {b} is quicker; medians of the rounds)")
                if "minsn" in sa and "minsn" in sb:
                    lines.append(f"gain {b} over {a}, {name}: instructions {gain(sa['minsn'], sb['minsn']):+.2f} %  "
                                 f"cycles {gain(sa['mcyc'], sb['mcyc']):+.2f} %  (+ = {b} needs fewer; the instruction count is the trusted figure)")
                    lines.append(f"gain {b} over {a}, {name}: best round of {sa['rounds']}: mean ms {gain(sa['mean_range'][0], sb['mean_range'][0]):+.1f} %  "
                                 f"cycles {gain(sa['mcyc_min'], sb['mcyc_min']):+.2f} %  (the least disturbed round of each side)")
    for label, per in (shares or {}).items():
        for name in phases:
            h = per.get(name)
            if h and h["samples"] and "top" in h:
                parts = ", ".join(f"{sym[:72]} {pct:.1f}" for sym, pct in h["top"][:top])
                lines.append(f"hot {label} {name} ({h['samples']} samples): {parts}")
            elif h and h["samples"]:
                lines.append(f"hot {label} {name} ({h['samples']} samples), inclusive %:")
                lines.extend(f"    {pct:6.2f}  {sym[:110]}" for sym, pct in h["incl"][:top * 3])
                lines.append(f"hot {label} {name}, self %:")
                lines.extend(f"    {pct:6.2f}  {sym[:110]}" for sym, pct in h["self"][:top * 2])
    return "\n".join(lines)


def load_line():
    try:
        return Path("/proc/loadavg").read_text().split()[:3]
    except OSError:
        return None


def allow_counters():
    """The probe counts instructions with perf_event_open on its own thread: needs kernel.perf_event_paranoid <= 2 (4 on the
    VM, where only root may count). Lowers it to 2 (user-space counting only, no kernel access) through sudo when it is higher;
    returns the value in force, or None where there is no /proc entry (not Linux)."""
    f = Path("/proc/sys/kernel/perf_event_paranoid")
    try:
        v = int(f.read_text())
    except (OSError, ValueError):
        return None
    if v > 2:
        subprocess.run(["sudo", "-n", "sysctl", "-q", "-w", "kernel.perf_event_paranoid=2"], check=False)
        try:
            v = int(f.read_text())
        except (OSError, ValueError):
            pass
    return v


def loadavg1():
    line = load_line()
    return float(line[0]) if line else None


def wait_quiet(max_load, timeout=600, poll=10):
    """Waits until the 1-minute load average is at most `max_load` (other jobs on the shared VM slow the tick thread down by
    up to 50 %: BENCH-DET), at most `timeout` seconds; returns (load at the end, seconds waited). max_load None: no wait."""
    import time
    t0 = time.time()
    cur = loadavg1()
    while max_load is not None and cur is not None and cur > max_load and time.time() - t0 < timeout:
        time.sleep(poll)
        cur = loadavg1()
    return cur, round(time.time() - t0)


def build(cargo, env, target, repo, frame_pointers=False):
    """The release perf_probe of the checkout at `repo`, into `target`; returns the binary's path. frame_pointers: for the
    call-graph profile (perf record -g walks the frame pointers; the code is the same otherwise)."""
    if frame_pointers:
        env = dict(env, RUSTFLAGS=(env.get("RUSTFLAGS", "") + " -C force-frame-pointers=yes").strip())
    cmd = [cargo, "build", "--release", "-p", "mc-server", "--features", "perf-probe,perf-layer", "--example",
           "perf_probe", "--target-dir", str(target)]
    p = subprocess.run(cmd, cwd=repo, env=env, capture_output=True, text=True)
    if p.returncode != 0:
        raise SystemExit("[perfbench] build failed:\n" + "\n".join(p.stderr.splitlines()[-40:]))
    return target / "release" / "examples" / "perf_probe"


def checkout(repo, sha, tool):
    """The checkout of `sha`, with the probe's source taken from `tool` (the commit this script runs from): both sides of
    an A/B bench run the same perf_probe, whatever the older revision's probe looked like."""
    subprocess.run(["git", "-C", str(repo), "checkout", "-q", "--detach", "-f", sha], check=True)
    subprocess.run(["git", "-C", str(repo), "checkout", "-q", tool, "--", PROBE_DIR], check=True)


def run_probe(binary, out, phases, log, perf_data=None, callgraph=False, probe_args=(), ticklog=None):
    Path(out).mkdir(parents=True, exist_ok=True)  # (`--digest` writes digest.txt into it; the probe does not create it)
    cmd = [str(binary), "--out", str(out), *(["--ticklog", str(ticklog)] if ticklog else []), *probe_args, *phases]
    if perf_data is not None:
        cmd = ["sudo", "-n", "perf", "record", "-F", "999", "-e", "cpu-clock", "-k", "CLOCK_MONOTONIC", *(["-g"] if callgraph else []),
               "-o", str(perf_data), "--", *cmd]
    before = load_line()
    p = subprocess.run(cmd, capture_output=True, text=True)
    log.write_text(p.stdout + "\n--- stderr ---\n" + p.stderr, encoding="utf-8")
    if p.returncode != 0:
        raise SystemExit(f"[perfbench] the probe failed ({p.returncode}), see {log}:\n{p.stderr[-2000:]}")
    return before


def profile(binary, bench, label, phases, top, callgraph=False, probe_args=()):
    """One `perf record` run of the probe: the tick thread's self shares inside each phase window (callgraph: the
    inclusive and self shares; the collapsed stacks go to stacks-<label>-<phase>.txt, one `a;b;c COUNT` line each)."""
    data = bench / f"prof-{label}.data"
    out = bench / f"prof-{label}"
    log = bench / f"prof-{label}.txt"
    run_probe(binary, out, phases, log, perf_data=data, callgraph=callgraph, probe_args=probe_args)
    uid, gid = os.getuid(), os.getgid()
    subprocess.run(["sudo", "-n", "chown", f"{uid}:{gid}", str(data)], check=False)
    subprocess.run(["sudo", "-n", "chown", "-R", f"{uid}:{gid}", str(out)], check=False)
    script = subprocess.run(["perf", "script", "--ns", "-i", str(data), "-F", "tid,time,ip,sym,dso"],
                            capture_output=True, text=True)
    parsed = parse_probe(log.read_text(encoding="utf-8"))
    if parsed["thread"] is None or not parsed["windows"]:
        raise SystemExit(f"[perfbench] {log} has no thread or windows: the probe needs the Linux build")
    if callgraph:
        res = inclusive(parse_perf_chains(script.stdout), parsed["windows"], int(parsed["thread"]), top=max(top, 60))
        for name, h in res.items():
            (bench / f"stacks-{label}-{name}.txt").write_text("".join(f"{s} {k}\n" for s, k in h.pop("stacks")), encoding="utf-8")
        return res
    return hotspots(parse_perf_script(script.stdout), parsed["windows"], int(parsed["thread"]), top)


def cmd_run(a):
    a.phases = resolve_phases(a.scene, a.phases)
    import testpar  # the cargo environment the other tools use (tools/scripts/testpar.py)
    env = testpar.cargo_env()
    cargo = testpar.cargo_exe(env)
    bench = Path(a.out).resolve()
    shutil.rmtree(bench, ignore_errors=True)
    bench.mkdir(parents=True)
    target = Path(a.target).resolve() if a.target else bench / "target"
    labels = ["A", "B"] if len(a.rev) == 2 else ["R"]
    revs = a.rev if a.rev else [None]
    tool = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "HEAD"], capture_output=True, text=True, check=True).stdout.strip()
    print(f"[perfbench] perf_event_paranoid {allow_counters()} (<= 2: the probe counts instructions)", flush=True)
    bins, meta = {}, {}
    for label, sha in zip(labels, revs):
        if sha is not None:
            checkout(ROOT, sha, tool)
        head = subprocess.run(["git", "-C", str(ROOT), "rev-parse", "--short=8", "HEAD"], capture_output=True, text=True).stdout.strip()
        print(f"[perfbench] {label}: building {head} (release, perf-probe + perf-layer)", flush=True)
        exe = build(cargo, env, target, ROOT)
        if a.callgraph and not a.no_profile:
            bins[label + "-fp"] = bench / f"perf_probe-{label}-fp"
            shutil.copy2(build(cargo, env, Path(str(target) + "-fp"), ROOT, frame_pointers=True), bins[label + "-fp"])
        bins[label] = bench / f"perf_probe-{label}"
        shutil.copy2(exe, bins[label])
        meta[label] = head
    pargs = {labels[0]: shlex.split(a.probe_args or "")}
    if len(labels) == 2:  # --probe-args-b: side B runs the probe with other flags (an on/off A/B of one revision: --rev X --rev X)
        pargs["B"] = shlex.split(a.probe_args_b if a.probe_args_b is not None else (a.probe_args or ""))
    runs = {label: {} for label in labels}
    loads = []
    for r in range(1, a.rounds + 1):
        for label in labels:
            log = bench / f"run-{label}-{r}.txt"
            quiet = wait_quiet(a.max_load)
            load = run_probe(bins[label], bench / f"work-{label}", a.phases, log, probe_args=pargs[label],
                             ticklog=bench / f"ticks-{label}-{r}.csv")
            loads.append({"round": r, "rev": label, "load": load, "load_before_wait": quiet[0], "waited_s": quiet[1],
                          "load_after": load_line()})
            parsed = parse_probe(log.read_text(encoding="utf-8"))
            for name in a.phases:
                if name not in parsed["phases"]:
                    raise SystemExit(f"[perfbench] phase {name} missing from {log}")
                if parsed["phases"][name]["ticks"] > 0:  # gen / save have no per-tick timing: nothing to take medians of
                    runs[label].setdefault(name, []).append(parsed["phases"][name])
            line = "  ".join(f"{n} mean {parsed['phases'][n]['mean']:.3f} p95 {parsed['phases'][n]['p95']:.3f}"
                             + (f" Minsn/tick {parsed['phases'][n]['imean']:.4f}" if "imean" in parsed["phases"][n] else "")
                             for n in a.phases if parsed["phases"][n]["ticks"] > 0)
            print(f"[perfbench] round {r} {label} (load {load[0] if load else '?'} at the start): {line}", flush=True)
            # (`--probe-args --digest`: the probe's per-phase determinism lines, equal between revisions when the behaviour is)
            for dl in log.read_text(encoding="utf-8").splitlines():
                if dl.strip().startswith("DIGEST "):
                    print(f"[perfbench] round {r} {label} {dl.strip()}", flush=True)
    shares = {}
    if not a.no_profile:
        for label in labels:
            print(f"[perfbench] profiling {label} (perf record)", flush=True)
            shares[label] = profile(bins.get(label + "-fp", bins[label]), bench, label, a.phases, a.top, callgraph=a.callgraph, probe_args=pargs[label])
    summary = summarise(runs)
    timed = [n for n in a.phases if any(n in summary[label] for label in labels)]
    text = table(summary, labels, timed, shares, top=8 if not a.callgraph else 20)
    print(text, flush=True)
    if a.report:
        Path(a.report).parent.mkdir(parents=True, exist_ok=True)
        Path(a.report).write_text(json.dumps({"revs": meta, "rounds": a.rounds, "phases": a.phases, "summary": summary,
                                              "shares": shares, "loads": loads, "table": text}, indent=1), encoding="utf-8")
        print(f"[perfbench] report: {a.report}", flush=True)
    return 0


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--rev", action="append", default=[], help="a commit (A, then B); none = the checkout as it is")
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--phases", nargs="+", default=None, help="probe phases (default: crowd busy)")
    ap.add_argument("--scene", choices=sorted(SCENES), help="a named phase list: survey-busy = fly crowd busy tnt (the survey's ~2900-entity busy)")
    ap.add_argument("--out", default=str(ROOT / "perfbench-out"), help="the bench's dir (wiped first)")
    ap.add_argument("--target", help="the cargo target dir (default: inside --out)")
    ap.add_argument("--top", type=int, default=10)
    ap.add_argument("--probe-args", help="extra flags for the probe, before the phase names (quoted string, e.g. \"--seed 7 --dmd 60\")")
    ap.add_argument("--probe-args-b", help="the same for side B (default: --probe-args)")
    ap.add_argument("--max-load", type=float, help="before each probe run wait (up to 10 min) until the VM's 1-minute load average is at most this (other jobs slow the tick thread down: BENCH-DET)")
    ap.add_argument("--no-profile", action="store_true")
    ap.add_argument("--callgraph", action="store_true", help="the profile run uses frame pointers + perf record -g: inclusive shares, stacks-*.txt files")
    ap.add_argument("--report")
    a = ap.parse_args(argv)
    if len(a.rev) > 2:
        raise SystemExit("perfbench: at most two --rev (A then B)")
    return cmd_run(a)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
