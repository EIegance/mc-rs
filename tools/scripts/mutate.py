#!/usr/bin/env python3
"""
mutate.py - mutation testing of a slice in parallel git worktrees (U:/mcwt/w0.., see worktree.py), each with its own
target directory, all reset to the main tree's HEAD (the committed state: commit the slice first).

A mutants file is Python defining MUTS = [(path, old, new), ...]: `old` must occur exactly once in the file (else
SKIP). Each mutant is applied, the test command run, the file restored. Verdicts: KILLED only on "test result:
FAILED" (or a timeout); SURVIVED on "test result: ok."; COMPILE-ERROR / NO-RESULT otherwise.

Usage:
  python -I tools/scripts/mutate.py MUTANTS.py --cmd "cargo test -p mc-server --release --test oracle_breed" [-n 6]
  python -I tools/scripts/mutate.py MUTANTS.py --test mc-server/oracle_breed [--test mc-core/oracle_ticks] [-n 6]
  python -I tools/scripts/mutate.py MUTANTS.py --testpar "-p mc-server" [-j 8] [-n 3]
      every test the testpar arguments select, in parallel per mutant (-j each), stopping at the first failure

Release builds are incremental here (CARGO_PROFILE_RELEASE_INCREMENTAL): a mutant recompiles only what it touches.
Writes U:/mcwt/reports/mutate-<name>.txt; the last line is the summary.
"""
import argparse
import concurrent.futures
import os
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testpar  # noqa: E402
import worktree  # noqa: E402


def kill_tree(proc):
    """Kills a process and its children (Windows: taskkill /T; elsewhere the process group is not tracked: kill it)."""
    if os.name == "nt":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(proc.pid)], capture_output=True)
    else:
        proc.kill()


def load_mutants(path):
    ns = {}
    exec(compile(open(path, encoding="utf-8").read(), str(path), "exec"), ns)
    return ns["MUTS"]


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("mutants")
    ap.add_argument("--cmd")
    ap.add_argument("--test", action="append", default=[], help="PACKAGE/TESTFILE (repeatable)")
    ap.add_argument("-n", type=int, default=6, help="parallel worktrees")
    ap.add_argument("--base", type=int, default=0, help="first worktree number (w<base>..): run two mutations at once")
    ap.add_argument("--timeout", type=int, default=1500)
    ap.add_argument("--testpar", help="testpar.py arguments: run those tests in parallel per mutant")
    ap.add_argument("-j", type=int, default=8, help="test processes per worktree with --testpar")
    a = ap.parse_args(argv)
    if a.testpar:
        cmd = None
    elif a.cmd:
        cmd = a.cmd
    else:
        by_pkg = {}
        for t in a.test:
            pkg, name = t.split("/")
            by_pkg.setdefault(pkg, []).append(name)
        cmd = " && ".join(f"cargo test -p {p} --release " + " ".join(f"--test {n}" for n in ns) for p, ns in by_pkg.items())
    testpar.lower_priority()
    muts = load_mutants(a.mutants)
    env = testpar.cargo_env()
    env["CARGO_PROFILE_RELEASE_INCREMENTAL"] = "true"
    head = worktree.rev_parse("HEAD")
    name = Path(a.mutants).stem
    print(f"[mutate] {len(muts)} mutants of {head[:8]} on {a.n} worktrees: {cmd or 'testpar ' + a.testpar}", flush=True)
    t0 = time.time()
    work = [[] for _ in range(a.n)]
    for idx, m in enumerate(muts):
        work[idx % a.n].append((idx, m))

    def worker(i, items):
        d = worktree.prepare(f"w{a.base + i}", head)
        wenv = dict(env)
        wenv["CARGO_TARGET_DIR"] = str(worktree.WT / f"target{a.base + i}")
        res = []
        for idx, (f, old, new) in items:
            p = d / f
            s = p.read_text(encoding="utf-8")
            label = old.strip().split("\n")[0][:70]
            if s.count(old) != 1:
                res.append((idx, "SKIP", label, f"occurs {s.count(old)} times"))
                print(idx, "SKIP", label, flush=True)
                continue
            p.write_text(s.replace(old, new), encoding="utf-8", newline="\n")
            try:
                if cmd is None:
                    tp = [sys.executable, "-I", str(Path(__file__).resolve().parent / "testpar.py"), "--root", str(d),
                          "--target-dir", wenv["CARGO_TARGET_DIR"], "--profile", "release", "--no-doc", "--fail-fast",
                          "-j", str(a.j), *a.testpar.split()]
                    r = subprocess.run(tp, cwd=d, env=wenv, capture_output=True, text=True, encoding="utf-8",
                                       errors="replace", timeout=a.timeout)
                    out = r.stdout + r.stderr
                    # testpar's summary line stands for cargo's
                    if " failed; build" in out and r.returncode == 1:
                        out += " test result: FAILED"
                    elif r.returncode == 0:
                        out += " test result: ok."
                else:
                    # Popen so a timeout can kill the whole process tree (a looping test exe would otherwise outlive
                    # the shell and hold the worktree's target directory for hours)
                    proc = subprocess.Popen(cmd, shell=True, cwd=d, env=wenv, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                            text=True, encoding="utf-8", errors="replace")
                    try:
                        out = proc.communicate(timeout=a.timeout)[0]
                    except subprocess.TimeoutExpired:
                        kill_tree(proc)
                        out = proc.communicate()[0] or ""
                        raise
                timed_out = False
            except subprocess.TimeoutExpired:
                out, timed_out = "", True
            finally:
                p.write_text(s, encoding="utf-8", newline="\n")
            if timed_out or "test result: FAILED" in out:
                v = "KILLED"
            elif "test result: ok." in out:
                v = "SURVIVED"
            elif "error[" in out or "error:" in out:
                v = "COMPILE-ERROR"
            else:
                v = "NO-RESULT"
            res.append((idx, v, label, out[-400:] if v in ("COMPILE-ERROR", "NO-RESULT") else ""))
            print(idx, v, label, flush=True)
        return res

    with concurrent.futures.ThreadPoolExecutor(a.n) as ex:
        results = sorted(r for part in ex.map(lambda x: worker(*x), enumerate(work)) for r in part)
    counts = {}
    for _, v, _, _ in results:
        counts[v] = counts.get(v, 0) + 1
    lines = [f"{idx} {v} {label}" + (f"\n    {tail}" if tail else "") for idx, v, label, tail in results]
    summary = f"summary {name}: {counts} in {time.time() - t0:.0f}s"
    reports = worktree.WT / "reports"
    reports.mkdir(parents=True, exist_ok=True)
    (reports / f"mutate-{name}.txt").write_text("\n".join(lines + [summary]) + "\n", encoding="utf-8")
    print("--- sorted ---\n" + "\n".join(lines) + "\n" + summary, flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
