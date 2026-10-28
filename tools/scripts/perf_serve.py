#!/usr/bin/env python3
"""perf_serve.py - call-graph profile of the dedicated server under a bot soak (docs/SERVER_PERF.md, re-profile 2026-10-21).

    python -I tools/scripts/perf_serve.py run --bin DIR --out DIR [--bots 12] [--minutes 6] [--warmup 60] [--profile-seconds 180]
    python -I tools/scripts/perf_serve.py vm  [--vm oracle] [--bots 12] [--minutes 6] ...    # build with frame pointers + run on the VM

`run` (Linux, `sudo -n perf`): starts `mc_serve` (the soak_serve.py setup: `mc_bot --portal --churn` bots that join, walk, build,
fight, chat, die, travel through portals), waits --warmup seconds, then `perf record -F 999 -g -p <server pid>` for
--profile-seconds. The report (OUT/perf-serve.txt) splits the samples by thread (comm), then for the tick thread (the main
thread: it also runs every socket read, write and the CFB8 encryption, netio.rs is non-blocking and polled) gives the inclusive
and self shares; OUT/stacks-tick.txt holds its collapsed stacks (`a;b;c COUNT`, root first) for tools/scripts/perf_stacks.py.
"""
import argparse
import re
import shutil
import subprocess
import sys
import threading
import time
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import soak_serve  # noqa: E402
from perfbench import perf_symbol  # noqa: E402

HEAD_RE = re.compile(r"^\s*(.+?)\s+(\d+)\s+(\d+)\.(\d{9}):\s*$")
LINE_RE = re.compile(r"^\s+([0-9a-f]+)\s*(.*?)\s*$")


def parse_chains(text):
    r"""`perf script --ns -F comm,tid,time,ip,sym,dso` of a `perf record -g` run -> [(comm, tid, [symbols, leaf first])].

    >>> t = "File IO Thread 7 1.000000200:  \n\t a1 leaf (/x/b)\n\t a2 root (/x/b)\n\nmc_serve 5 1.000000300:  \n\t a1 f (/x/b)\n\n"
    >>> parse_chains(t)
    [('File IO Thread', 7, ['leaf', 'root']), ('mc_serve', 5, ['f'])]
    """
    out, cur = [], None
    for line in text.splitlines():
        m = HEAD_RE.match(line)
        if m:
            cur = (m.group(1), int(m.group(2)), [])
            out.append(cur)
            continue
        m = LINE_RE.match(line)
        if m and cur is not None:
            cur[2].append(perf_symbol(m.group(2)))
    return [c for c in out if c[2]]


def shares(chains, top):
    """(inclusive, self, stacks) of a thread's chains: percent lists, and the Counter of collapsed stacks."""
    n = len(chains)
    inc, own, st = Counter(), Counter(), Counter()
    for _, _, chain in chains:
        own[chain[0]] += 1
        for sym in set(chain):
            inc[sym] += 1
        st[";".join(reversed(chain))] += 1

    def pct(c):
        return [(sym, 100.0 * k / n) for sym, k in c.most_common(top)]
    return pct(inc), pct(own), st


def cmd_run(a):
    bindir, out = Path(a.bin), Path(a.out)
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir(parents=True)
    work = out / "serve"
    ops = [x for i in range(a.bots) for x in ("--op", f"Bot{i + 1}")]
    s = soak_serve.Server(bindir, work, a.port, ["--max", str(a.bots + 4), "--seed", str(a.seed), *ops], env={"MC_TICKSTAT": "20"}, name="server")
    res = {}
    try:
        s.wait_ready()
        s.cmd("gamerule doDaylightCycle false")
        s.cmd("time set 13000")
        t = threading.Thread(target=lambda: res.update(o=soak_serve.bot(bindir, out, a.port, "Bot", a.bots, a.minutes, seed=a.seed, extra=["--portal", "--churn"])))
        t.start()
        time.sleep(a.warmup)
        data = out / "perf.data"
        print(f"[perf_serve] recording pid {s.p.pid} for {a.profile_seconds} s", flush=True)
        subprocess.run(["sudo", "-n", "perf", "record", "-F", "999", "-e", "cpu-clock", "-g", "-p", str(s.p.pid), "-o", str(data), "--",
                        "sleep", str(a.profile_seconds)], capture_output=True, text=True)
        t.join()
        log = s.text()
        s.stop()
    finally:
        s.kill()
    uid = subprocess.run(["id", "-u"], capture_output=True, text=True).stdout.strip()
    subprocess.run(["sudo", "-n", "chown", f"{uid}:{uid}", str(data)], check=False)
    script = subprocess.run(["perf", "script", "--ns", "-i", str(data), "-F", "comm,tid,time,ip,sym,dso"], capture_output=True, text=True).stdout
    chains = parse_chains(script)
    total = len(chains)
    lines = [f"samples {total} ({total / 999.0:.1f} cpu-s of {a.profile_seconds} s wall, all threads of the server)", ""]
    by_thread = Counter((c, tid) for c, tid, _ in chains)
    lines.append("threads (comm, tid): samples, cpu-s, percent of all")
    for (c, tid), n in by_thread.most_common(12):
        lines.append(f"  {c[:24]:<24} {tid:>7} {n:>8} {n / 999.0:7.1f} s {100.0 * n / total:6.1f} %")
    tick_tid = s.p.pid
    tick = [c for c in chains if c[1] == tick_tid]
    lines.append("")
    lines.append(f"tick thread (tid {tick_tid}, comm {tick[0][0] if tick else '?'}): {len(tick)} samples = {len(tick) / 999.0:.1f} cpu-s "
                 f"({100.0 * len(tick) / (a.profile_seconds * 999.0):.0f} % of one core)")
    inc, own, st = shares(tick, 90)
    lines.append("inclusive % of the tick thread:")
    lines += [f"  {p:6.2f}  {sym[:120]}" for sym, p in inc]
    lines.append("self %:")
    lines += [f"  {p:6.2f}  {sym[:120]}" for sym, p in own[:45]]
    (out / "stacks-tick.txt").write_text("".join(f"{k} {n}\n" for k, n in st.most_common()), encoding="utf-8")
    for (c, tid), n in by_thread.most_common(6):
        if tid == tick_tid:
            continue
        _, o2, _ = shares([x for x in chains if x[1] == tid], 8)
        lines.append("")
        lines.append(f"thread {c} {tid} ({n} samples) self top: " + ", ".join(f"{sym[:60]} {p:.1f}" for sym, p in o2))
    stats = [l for l in log.splitlines() if l.startswith("[tickstat]")]
    lines.append("")
    lines += stats[:2] + stats[-4:]
    lines.append("bot summary:")
    lines += [l for l in res.get("o", "").splitlines() if l.startswith("Bot") and "sessions" in l][:6]
    (out / "perf-serve.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines))
    return 0


def cmd_vm(a):
    import remote  # noqa: E402

    sha = remote.snapshot_commit()
    remote.sync(a.vm, [sha])
    name = remote.snapname_for_cwd()
    tgt = f"$HOME/mcwt/target-{name}-fp"
    out = f"$HOME/mcwt/perfserve-{name}"
    body = (f"RUSTFLAGS=\"-C force-frame-pointers=yes\" cargo build --release -p mc-server --bins --features mc-server/perf-layer --target-dir \"{tgt}\" 2>&1 | tail -3\n"
            f"python3 -I tools/scripts/perf_serve.py run --bin \"{tgt}/release\" --out \"{out}\" --bots {a.bots} --minutes {a.minutes} "
            f"--seed {a.seed} --port {a.port} --warmup {a.warmup} --profile-seconds {a.profile_seconds}\n")
    job, rc = remote.run(a.vm, "perfserve", name, sha, body)
    dest = remote.REPORTS / f"perfserve-{name}-{a.vm}-{a.bots}"
    shutil.rmtree(dest, ignore_errors=True)
    dest.mkdir(parents=True, exist_ok=True)
    remote.scp_from(a.vm, f"mcwt/perfserve-{name}/perf-serve.txt", dest / "perf-serve.txt")
    remote.scp_from(a.vm, f"mcwt/perfserve-{name}/stacks-tick.txt", dest / "stacks-tick.txt")
    print(f"[perf_serve] report in {dest}")
    return rc


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("run", "vm"):
        p = sub.add_parser(name)
        p.add_argument("--bots", type=int, default=12)
        p.add_argument("--minutes", type=float, default=6)
        p.add_argument("--warmup", type=float, default=60)
        p.add_argument("--profile-seconds", type=int, default=180)
        p.add_argument("--seed", type=int, default=7)
        p.add_argument("--port", type=int, default=25610)
        if name == "run":
            p.add_argument("--bin", required=True)
            p.add_argument("--out", required=True)
        else:
            p.add_argument("--vm", default="oracle")
    a = ap.parse_args(argv)
    return cmd_run(a) if a.cmd == "run" else cmd_vm(a)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
