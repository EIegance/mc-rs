#!/usr/bin/env python3
"""
mutate.py - mutation testing of a slice in parallel git worktrees (U:/mcwt/w<N> on Windows, <checkout>/../mcwt/w<N>
elsewhere, $MCR_WT overrides; see worktree.py), each with its own target directory (<that dir>/target<N>), all reset to
the main tree's HEAD (the committed state: commit the slice first). Linux works the same (docs/CLOUD.md).

A mutants file is Python defining MUTS = [(path, old, new), ...]: `old` must occur exactly once in the file (else
SKIP). Each mutant is applied, the test command run, the file restored byte for byte. Verdicts: KILLED only on "test
result: FAILED" (or a timeout); SURVIVED on "test result: ok."; COMPILE-ERROR / NO-RESULT otherwise.

Reliability (D153):
- Cargo decides what to rebuild from mtimes, so every write of a mutated file (the mutant and the restore) takes an
  mtime strictly later than the file's previous one (write_file). A verdict counts only when the build printed
  `Compiling <crate>` for the crate the mutant is in (crates/<crate>/...), whenever the tests depend on that crate
  (cargo metadata). A build that did not recompile is retried once and then reported as STALE-BUILD (no verdict).
  Every result line lists the crates the mutant's build compiled.
- Each run writes U:/mcwt/reports/<name>-<timestamp>/: results.txt (one line per mutant, the summary last) and m<idx>.log
  (each mutant's output). The directory is printed at the start and at the end.
- Every worktree in use is locked (U:/mcwt/w<N>.lock, the pid; worktree.lock_worktree): two runs never reset or build
  in the same worktree. A busy number is skipped and the next free one taken (--base is the first number tried).
- --recheck: after the batch every SURVIVED mutant runs once more; a verdict that changes is reported as FLAKY (with
  both verdicts; counted in the summary).

Usage:
  python -I tools/scripts/mutate.py MUTANTS.py --cmd "cargo test -p mc-server --release --test oracle_breed" [-n 6]
  python -I tools/scripts/mutate.py MUTANTS.py --test mc-server/oracle_breed [--test mc-core/oracle_ticks] [-n 6]
  python -I tools/scripts/mutate.py MUTANTS.py --testpar "-p mc-server" [-j 8] [-n 3]
      every test the testpar arguments select, in parallel per mutant (-j each), stopping at the first failure
  options: --base N (first worktree number tried; two runs at once use different bases), --timeout S (per mutant,
  default 1500, the process tree is killed), --recheck
  e.g. python -I tools/scripts/mutate.py tests/mutants/D135_placeblocks.py --test mc-server/oracle_placeblocks -n 2 --base 20 --recheck
"""
import argparse
import concurrent.futures
import json
import os
import re
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import testpar  # noqa: E402
import worktree  # noqa: E402

COMPILING = re.compile(r"^\s*Compiling (\S+) v", re.M)
PKG_FLAG = re.compile(r"(?:-p|--package)[ =]+([\w.-]+)")


# POSIX: every test command starts a session of its own (its pid is the process group), so a timeout can kill the
# shell, cargo and the test binaries together; killing only the shell would leave cargo holding the output pipe
POPEN_GROUP = {} if os.name == "nt" else {"start_new_session": True}


def kill_tree(proc):
    """Kills a process and its children (Windows: taskkill /T; POSIX: the process group POPEN_GROUP started)."""
    if os.name == "nt":
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(proc.pid)], capture_output=True)
    else:
        import signal
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except OSError:
            proc.kill()


def load_mutants(path):
    ns = {}
    exec(compile(open(path, encoding="utf-8").read(), str(path), "exec"), ns)
    return ns["MUTS"]


def write_file(p, data):
    """Writes p with an mtime strictly later than its previous one: cargo's fingerprints compare mtimes, and a rewrite
    within the clock's resolution (the restore right after a mutant's build) must still look newer than that build."""
    try:
        prev = p.stat().st_mtime
    except OSError:
        prev = 0.0
    p.write_bytes(data)
    t = max(time.time(), prev + 1.0)
    os.utime(p, (t, t))


def crate_of(path):
    """The workspace crate a path belongs to ('crates/mc-core/...' -> 'mc-core'), else None."""
    parts = path.replace("\\", "/").split("/")
    return parts[1] if len(parts) > 2 and parts[0] == "crates" else None


def required_crates(d, env, pkgs):
    """The workspace crates the tests of `pkgs` (None: the whole workspace) build against, themselves included. A
    mutant outside them is never rebuilt by these tests, so no 'Compiling' line is expected for it."""
    r = subprocess.run([testpar.cargo_exe(env), "metadata", "--format-version", "1"], cwd=d, env=env, capture_output=True,
                       text=True, encoding="utf-8", errors="replace", check=True)
    meta = json.loads(r.stdout)
    names = {p["id"]: p["name"] for p in meta["packages"]}
    deps = {node["id"]: [x["pkg"] for x in node["deps"]] for node in meta["resolve"]["nodes"]}
    start = [i for i in meta["workspace_members"] if pkgs is None or names[i] in pkgs]
    seen, stack = set(), list(start)
    while stack:
        i = stack.pop()
        if i not in seen:
            seen.add(i)
            stack.extend(deps.get(i, []))
    return {names[i] for i in seen}


def execute(cmd, testpar_args, d, wenv, a):
    """Runs the tests once in worktree d. Returns (output, timed_out)."""
    if testpar_args is None:
        proc = subprocess.Popen(cmd, shell=True, cwd=d, env=wenv, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                                text=True, encoding="utf-8", errors="replace", **POPEN_GROUP)
    else:
        tp = [sys.executable, "-I", str(HERE / "testpar.py"), "--root", str(d), "--target-dir", wenv["CARGO_TARGET_DIR"],
              "--profile", "release", "--no-doc", "--fail-fast", "--show-builds", "-j", str(a.j), *testpar_args.split()]
        proc = subprocess.Popen(tp, cwd=d, env=wenv, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                                encoding="utf-8", errors="replace", **POPEN_GROUP)
    try:
        out = proc.communicate(timeout=a.timeout)[0] or ""
    except subprocess.TimeoutExpired:
        kill_tree(proc)
        proc.communicate()
        return "", True
    if testpar_args is not None:
        # testpar's summary line stands for cargo's
        if " failed; build" in out and proc.returncode == 1:
            out += " test result: FAILED"
        elif proc.returncode == 0:
            out += " test result: ok."
    return out, False


def encode(text, raw):
    """The file's bytes for the mutated text: the original's line endings (the text is read with LF only)."""
    return (text.replace("\n", "\r\n") if b"\r\n" in raw else text).encode("utf-8")


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("mutants")
    ap.add_argument("--cmd")
    ap.add_argument("--test", action="append", default=[], help="PACKAGE/TESTFILE (repeatable)")
    ap.add_argument("-n", type=int, default=6, help="parallel worktrees")
    ap.add_argument("--base", type=int, default=0, help="first worktree number tried (w<base>..): two runs at once")
    ap.add_argument("--timeout", type=int, default=1500)
    ap.add_argument("--testpar", help="testpar.py arguments: run those tests in parallel per mutant")
    ap.add_argument("-j", type=int, default=8, help="test processes per worktree with --testpar")
    ap.add_argument("--recheck", action="store_true", help="re-run every SURVIVED mutant once; changed verdicts are FLAKY")
    a = ap.parse_args(argv)
    if a.testpar:
        cmd, pkgs = None, [m for m in PKG_FLAG.findall(a.testpar)] or None
    elif a.cmd:
        cmd = a.cmd
        pkgs = None if "--workspace" in cmd else (PKG_FLAG.findall(cmd) or None)
    else:
        by_pkg = {}
        for t in a.test:
            pkg, name = t.split("/")
            by_pkg.setdefault(pkg, []).append(name)
        cmd = " && ".join(f"cargo test -p {p} --release " + " ".join(f"--test {n}" for n in ns) for p, ns in by_pkg.items())
        pkgs = list(by_pkg)
    testpar.lower_priority()
    testpar.heavy_slot()
    muts = load_mutants(a.mutants)
    env = testpar.cargo_env()
    env["MCR_NO_HEAVY_LOCK"] = "1"
    env["CARGO_PROFILE_RELEASE_INCREMENTAL"] = "true"
    head = worktree.rev_parse("HEAD")
    name = Path(a.mutants).stem
    stamp = time.strftime("%Y%m%d-%H%M%S")
    outdir = worktree.WT / "reports" / f"{name}-{stamp}"
    k = 1
    while outdir.exists():
        outdir = worktree.WT / "reports" / f"{name}-{stamp}-{k}"
        k += 1
    outdir.mkdir(parents=True)
    print(f"[mutate] report dir: {outdir}", flush=True)
    print(f"[mutate] {len(muts)} mutants of {head[:8]} on {a.n} worktrees from w{a.base}: {cmd or 'testpar ' + a.testpar}",
          flush=True)
    t0 = time.time()
    items = [(idx, f, old, new) for idx, (f, old, new) in enumerate(muts)]
    lock_mu = threading.Lock()

    def one(idx, f, old, new, d, wenv, required):
        """One mutant: apply, test, restore; returns (idx, verdict, label, rebuilt crates, tail)."""
        p = d / f
        raw = p.read_bytes()
        s = raw.decode("utf-8").replace("\r\n", "\n")
        label = old.strip().split("\n")[0][:70]
        if s.count(old) != 1:
            with lock_mu:
                print(idx, "SKIP", label, flush=True)
            return idx, "SKIP", label, [], f"occurs {s.count(old)} times"
        mutated = s.replace(old, new)
        crate = crate_of(f)
        must_build = crate is not None and crate in required
        tries = 0
        while True:
            write_file(p, encode(mutated, raw))
            try:
                out, timed_out = execute(cmd, a.testpar, d, wenv, a)
            finally:
                write_file(p, raw)
            if timed_out or "test result: FAILED" in out:
                v = "KILLED"
            elif "test result: ok." in out:
                v = "SURVIVED"
            elif "error[" in out or "error:" in out:
                v = "COMPILE-ERROR"
            else:
                v = "NO-RESULT"
            rebuilt = sorted(set(COMPILING.findall(out)))
            if v in ("KILLED", "SURVIVED") and must_build and not timed_out and crate not in rebuilt:
                tries += 1
                if tries < 2:
                    with lock_mu:
                        print(idx, f"retry: {crate} not recompiled", flush=True)
                    continue
                v = "STALE-BUILD"
            break
        (outdir / f"m{idx:03d}.log").write_text(out, encoding="utf-8", errors="replace")
        tail = out[-400:] if v in ("COMPILE-ERROR", "NO-RESULT", "STALE-BUILD") else ""
        with lock_mu:
            print(idx, v, label, f"[rebuilt {', '.join(rebuilt) or 'none'}]", flush=True)
        return idx, v, label, rebuilt, tail

    def run_batch(batch):
        """The batch's mutants over a.n locked worktrees; returns {idx: (verdict, label, rebuilt, tail)}."""
        work = [[] for _ in range(a.n)]
        for k2, it in enumerate(batch):
            work[k2 % a.n].append(it)

        def worker(i, its):
            if not its:
                return []
            num, lock = worktree.lock_worktree(a.base + i)
            try:
                d = worktree.prepare(f"w{num}", head)
                wenv = dict(env)
                wenv["CARGO_TARGET_DIR"] = str(worktree.WT / f"target{num}")
                required = required_crates(d, env, pkgs)
                return [one(idx, f, old, new, d, wenv, required) for idx, f, old, new in its]
            finally:
                worktree.unlock_worktree(lock)

        with concurrent.futures.ThreadPoolExecutor(a.n) as ex:
            parts = list(ex.map(lambda x: worker(*x), enumerate(work)))
        return {idx: (v, label, rebuilt, tail) for part in parts for idx, v, label, rebuilt, tail in part}

    results = run_batch(items)
    flaky = 0
    recheck_note = ""
    if a.recheck:
        survivors = [it for it in items if results[it[0]][0] == "SURVIVED"]
        print(f"[mutate] recheck: {len(survivors)} survivors run once more", flush=True)
        again = run_batch(survivors) if survivors else {}
        for idx, rv in sorted(again.items()):
            first = results[idx]
            if rv[0] != first[0]:
                flaky += 1
                results[idx] = ("FLAKY", first[1], first[2], first[3], f"first {first[0]}, recheck {rv[0]}")
            else:
                results[idx] = (first[0], first[1], first[2], first[3], "rechecked")
        recheck_note = f" recheck {len(survivors)}: {flaky} FLAKY"
    lines = []
    counts = {}
    for idx in sorted(results):
        v, label, rebuilt, tail = results[idx][:4]
        note = results[idx][4] if len(results[idx]) > 4 else ""
        counts[v] = counts.get(v, 0) + 1
        head_line = f"{idx} {v} {label} [rebuilt {', '.join(rebuilt) or 'none'}]"
        if note:
            head_line += f" ({note})"
        lines.append(head_line + (f"\n    {tail}" if tail else ""))
    summary = f"summary {name}: {counts}{recheck_note} in {time.time() - t0:.0f}s"
    (outdir / "results.txt").write_text("\n".join(lines + [summary]) + "\n", encoding="utf-8")
    print("--- sorted ---\n" + "\n".join(lines), flush=True)
    print(f"[mutate] report dir: {outdir}", flush=True)
    print(summary, flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
