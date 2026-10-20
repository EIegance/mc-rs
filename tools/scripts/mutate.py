#!/usr/bin/env python3
"""
mutate.py - mutation testing of a slice in parallel git worktrees (U:/mcwt/w<N> on Windows, <checkout>/../mcwt/w<N>
elsewhere, $MCR_WT overrides; see worktree.py), each with its own target directory (<that dir>/target<N>), all reset to
the main tree's HEAD (the committed state: commit the slice first). Linux works the same (docs/CLOUD.md).

A mutants file is Python defining MUTS = [(path, old, new), ...]: `old` must occur exactly once in the file (else
SKIP). Each mutant is applied, the test command run, the file restored byte for byte. Verdicts: KILLED only on "test
result: FAILED" (or a timeout); SURVIVED on "test result: ok."; COMPILE-ERROR / NO-RESULT otherwise. A failure whose every
failing test panicked on a missing golden file ("cannot read golden file", mc-golden) is INVALID, not KILLED: the
oracle was not captured, so the test never reached the mutated code.

Baseline (first, always): the unmutated tests run once in a locked worktree at HEAD, before any mutant. If a listed
test fails there, mutate.py refuses (exit 2) and names the tests; its log is in the report dir (baseline.log).
--allow-baseline-fail instead drops the failing --test entries from the run, with a printed warning and the names in
the report. Only --test lists can be narrowed this way; --cmd and --testpar baselines must pass.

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


GOLDEN_MISSING = "cannot read golden file"  # mc-golden's panic when the oracle has not captured the golden
RERUN = re.compile(r"to rerun pass `([^`]*)`")  # cargo's line per failing test binary, e.g. `-p mc-server --test x`
SECTION = re.compile(r"^---- (\S+) stdout ----$", re.M)  # cargo's header of each failing test's captured output


def golden_only_failure(out):
    """True when every failing test in `out` panicked on a missing golden file: the test never reached the mutated code,
    so the failure is INVALID, not a kill."""
    bodies = SECTION.split(out)[2::2]
    return bool(bodies) and all(GOLDEN_MISSING in b for b in bodies)


def test_cmd(by_pkg):
    """The mutant test command for {package: [test binary, ...]}: one cargo test per package, stopping at the first failure."""
    return " && ".join(f"cargo test -p {p} --release " + " ".join(f"--test {n}" for n in ns) for p, ns in by_pkg.items())


def failing_tests(out):
    """The (package, test binary) pairs cargo names as failing in `out`."""
    pairs = set()
    for spec in RERUN.findall(out):
        pkg, tgt = PKG_FLAG.search(spec), re.search(r"--test[ =]+([\w.-]+)", spec)
        if pkg and tgt:
            pairs.add((pkg.group(1), tgt.group(1)))
    return pairs


def encode(text, raw):
    """The file's bytes for the mutated text: the original's line endings (the text is read with LF only)."""
    return (text.replace("\n", "\r\n") if b"\r\n" in raw else text).encode("utf-8")


def main(argv):
    # Mutation runs never run on the user's Windows PC (user, 2026-10-15): slower than the VM and they starve other work.
    if os.name == "nt" and os.environ.get("MCR_ALLOW_LOCAL_MUTATE") != "1":
        print("[mutate] refused on the PC: run it on the VM - python -I tools/scripts/remote.py mutate <file> --test <t> --vm oracle")
        return 2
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
    ap.add_argument("--allow-baseline-fail", action="store_true",
                    help="if listed --test tests fail on the unmutated tree, exclude them (warned, listed in the report) "
                         "instead of refusing to run")
    a = ap.parse_args(argv)
    by_pkg = {}
    if a.testpar:
        cmd, pkgs = None, [m for m in PKG_FLAG.findall(a.testpar)] or None
    elif a.cmd:
        cmd = a.cmd
        pkgs = None if "--workspace" in cmd else (PKG_FLAG.findall(cmd) or None)
    else:
        for t in a.test:
            pkg, name = t.split("/")
            by_pkg.setdefault(pkg, []).append(name)
        cmd = test_cmd(by_pkg)
        pkgs = list(by_pkg)
    testpar.lower_priority()
    testpar.heavy_slot()
    muts = load_mutants(a.mutants)
    env = testpar.cargo_env()
    env["MCR_NO_HEAVY_LOCK"] = "1"
    env["CARGO_PROFILE_RELEASE_INCREMENTAL"] = "true"
    head = worktree.rev_parse("HEAD")
    # the golden captures of the checkout being tested (a VM snapshot's unlanded overlay): the mutation worktrees read them
    # first, as the snapshot's own tests do (worktree.link_overlay); None when it has none
    overlay = worktree.ROOT / worktree.GOLDEN_OVERLAY
    overlay = overlay if overlay.is_dir() else None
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

    # the baseline: the unmutated tests, once, in a worktree locked the same way the mutants' ones are
    base_num, base_lock = worktree.lock_worktree(a.base)
    try:
        d0 = worktree.prepare(f"w{base_num}", head, overlay=overlay)
        wenv0 = dict(env)
        wenv0["CARGO_TARGET_DIR"] = str(worktree.WT / f"target{base_num}")
        if a.testpar:
            outs = [execute(None, a.testpar, d0, wenv0, a)]
        elif a.cmd:
            outs = [execute(a.cmd, None, d0, wenv0, a)]
        else:  # one cargo run per package, --no-fail-fast, so every failing test is named
            outs = [execute(f"cargo test -p {p} --release --no-fail-fast " + " ".join(f"--test {n}" for n in ns),
                            None, d0, wenv0, a) for p, ns in by_pkg.items()]
    finally:
        worktree.unlock_worktree(base_lock)
    base_out = "".join(o for o, _ in outs)
    base_timed_out = any(t for _, t in outs)
    base_ok = (not base_timed_out and "test result: ok." in base_out and "test result: FAILED" not in base_out
               and not failing_tests(base_out) and (a.testpar or " failed; build" not in base_out))
    # (testpar's summary line always reads "N passed, M failed; build ..": for it `execute` has already appended
    # " test result: FAILED" when a test failed)
    (outdir / "baseline.log").write_text(base_out, encoding="utf-8", errors="replace")
    excluded = []
    if not base_ok:
        failing = failing_tests(base_out) if not a.testpar and not a.cmd else set()
        if a.allow_baseline_fail and failing and not a.testpar and not a.cmd:
            excluded = sorted(f"{p}/{t}" for p, t in failing)
            for p in list(by_pkg):
                by_pkg[p] = [t for t in by_pkg[p] if (p, t) not in failing]
                if not by_pkg[p]:
                    del by_pkg[p]
            if not by_pkg:
                print("[mutate] REFUSED: every listed test fails on the unmutated tree:", " ".join(excluded), flush=True)
                return 2
            cmd, pkgs = test_cmd(by_pkg), list(by_pkg)
            print(f"[mutate] WARNING: --allow-baseline-fail: excluding {len(excluded)} test(s) that fail on the unmutated "
                  f"tree: {' '.join(excluded)} (see {outdir / 'baseline.log'})", flush=True)
        else:
            names = " ".join(f"{p}/{t}" for p, t in sorted(failing)) or "(none could be named; see baseline.log)"
            print(f"[mutate] REFUSED: the unmutated tests fail (no mutant was run). Failing: {names}\n"
                  f"  Missing goldens are the usual cause: capture them, or rerun with --allow-baseline-fail to exclude "
                  f"the failing tests. Log: {outdir / 'baseline.log'}", flush=True)
            if not failing:
                print(base_out[-1500:], flush=True)
            return 2
    print(f"[mutate] baseline ok ({'excluded ' + str(len(excluded)) if excluded else 'all listed tests pass'})", flush=True)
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
            # (a test binary that aborts - a stack overflow, a signal - prints no "test result: FAILED", and the binaries before it print "ok")
            if timed_out or "test result: FAILED" in out or "fatal runtime error" in out or "error: test failed" in out:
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
        if v == "KILLED" and not timed_out and golden_only_failure(out):
            v = "INVALID"  # every failure is a missing golden: the mutated code never ran
        (outdir / f"m{idx:03d}.log").write_text(out, encoding="utf-8", errors="replace")
        tail = out[-400:] if v in ("COMPILE-ERROR", "NO-RESULT", "STALE-BUILD", "INVALID") else ""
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
                d = worktree.prepare(f"w{num}", head, overlay=overlay)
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
    if excluded:
        summary += f" [baseline excluded: {' '.join(excluded)}]"
    (outdir / "results.txt").write_text("\n".join(lines + [summary]) + "\n", encoding="utf-8")
    print("--- sorted ---\n" + "\n".join(lines), flush=True)
    print(f"[mutate] report dir: {outdir}", flush=True)
    print(summary, flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
