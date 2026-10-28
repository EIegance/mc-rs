#!/usr/bin/env python3
"""
verify.py - the pre-merge check of a commit, on a snapshot of it: a worktree at the revision (worktree.py), its own
target directory, the whole test suite in parallel for the profiles checked and release (testpar.py), and clippy.
The main tree stays free for editing while it runs. First, a cheap pre-step with no VM: the not-ported check
(np_triage.py --check) fails the verify when a panic says "not ported" and is neither kept nor listed in docs/NOT_PORTED.md.

Optional passes (off by default, so the default time does not change). Each runs only when the passes before it were green:
  --perf-layer   the performance layer (PERF.md): testpar --profile release with mc-server/perf-layer and
                 client/perf-layer, then clippy --all-targets with the same features (separate target dirs)
  --export       vanilla-export purity (hard rule 3): the snapshot's mc_serve writes a world and the ORIGINAL server loads
                 and re-saves it (check_world_export.py --exe)
  --no-clippy    skips every clippy pass (default and perf-layer)
  --release-only the shipped-build gate (land.py --full's default): the default-feature test pass runs the release profile
                 only (no checked profile), and with --perf-layer the default clippy pass is skipped (the perf-layer pass is
                 the shipped feature set). Without the flag both profiles and both clippy passes run, as before

Usage:
  python -I tools/scripts/verify.py [REV]          default HEAD
  python -I tools/scripts/verify.py REV --no-clippy -k oracle_breed
  python -I tools/scripts/verify.py REV --perf-layer --export

Writes U:/mcwt/reports/verify-<short rev>.txt (+ .json); prints "VERIFY OK <rev>" or "VERIFY FAILED <rev>" last.
"""
import os
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testpar  # noqa: E402
import worktree  # noqa: E402

PERF_FEATURES = ("mc-server/perf-layer", "client/perf-layer", "client/vulkan")  # = the player builds (package_personal.py)
OWN_FLAGS = ("--no-clippy", "--perf-layer", "--export", "--release-only")
# The two clippy passes: (label, cargo args, target dir under ~/mcwt). The first runs always, the second with --perf-layer.
# remote.py clippy runs exactly these (a lint that only shows with client/vulkan once failed a land that the agent's own
# clippy had passed), so the agents' clippy and the land's are one definition.
CLIPPY_PASSES = (
    ("clippy", ("--workspace", "--release", "--all-targets"), "target-clippy"),
    ("clippy perf-layer", ("--workspace", "--all-targets", "--features", ",".join(PERF_FEATURES)), "target-clippy-perf"),
)


def run_clippy(d, args, target, label):
    """cargo clippy <args> with -D warnings in the snapshot d; prints the complaints; True when clean."""
    env = testpar.cargo_env()
    p = subprocess.run([testpar.cargo_exe(env), "clippy", *args, "--target-dir", str(target), "--", "-D", "warnings"],
                       cwd=d, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
    ok = p.returncode == 0
    if not ok:
        print(p.stdout[-3000:] + p.stderr[-3000:])
    print(f"[verify] {label} {'clean' if ok else 'FAILED'}", flush=True)
    return ok


def export_check(d, target):
    """Vanilla-export purity (hard rule 3) on the snapshot: its release mc_serve builds a world, the original server
    loads and re-saves it (tools/scripts/check_world_export.py). True when it passes."""
    env = testpar.cargo_env()
    exe = target / "release" / ("mc_serve.exe" if os.name == "nt" else "mc_serve")
    p = subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "mc-server", "--target-dir", str(target)],
                       cwd=d, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
    if p.returncode != 0:
        print(p.stdout[-3000:] + p.stderr[-3000:])
        print("[verify] export FAILED (mc_serve did not build)", flush=True)
        return False
    p = subprocess.run([sys.executable, "-I", str(d / "tools" / "scripts" / "check_world_export.py"), "--exe", str(exe)],
                       cwd=d, capture_output=True, text=True, encoding="utf-8", errors="replace")
    print(p.stdout[-3000:] + p.stderr[-2000:])
    ok = p.returncode == 0
    print(f"[verify] export {'clean' if ok else 'FAILED'}", flush=True)
    return ok


def np_check(d):
    """Not-ported check (np_triage.py --check, NP-end) on the snapshot: every game-path panic is kept (tools/scripts/
    np_kept.txt) or listed in docs/NOT_PORTED.md. Reads the sources only, no VM. True when it passes; runs before the tests."""
    p = subprocess.run([sys.executable, "-I", str(d / "tools" / "scripts" / "np_triage.py"), "--check", "--root", str(d)],
                       cwd=d, capture_output=True, text=True, encoding="utf-8", errors="replace")
    print(p.stdout + p.stderr, end="", flush=True)
    ok = p.returncode == 0
    print(f"[verify] np-triage check {'clean' if ok else 'FAILED'}", flush=True)
    return ok


def main(argv):
    if any(a in ("-h", "--help") for a in argv):
        print(__doc__)
        return 0
    rev = argv[0] if argv and not argv[0].startswith("-") else "HEAD"
    rest = argv[1:] if argv and not argv[0].startswith("-") else argv
    clippy = "--no-clippy" not in rest
    perf = "--perf-layer" in rest
    export = "--export" in rest
    release_only = "--release-only" in rest
    rest = [a for a in rest if a not in OWN_FLAGS]
    if release_only:
        rest = ["--profile", "release", *rest]
    commit = worktree.rev_parse(rev)
    short = commit[:8]
    testpar.lower_priority()
    t0 = time.time()
    d = worktree.prepare("verify", commit)
    target = worktree.WT / "target-verify"
    reports = worktree.WT / "reports"
    reports.mkdir(parents=True, exist_ok=True)
    print(f"[verify] {short} in {d} (target {target})", flush=True)
    rc = testpar.main(["--root", str(d), "--target-dir", str(target), "--report", str(reports / f"verify-{short}.json"), *rest]) \
        if np_check(d) else 1
    ok = rc == 0
    if clippy and ok and not (release_only and perf):
        label, cargs, tdir = CLIPPY_PASSES[0]
        ok = run_clippy(d, list(cargs), worktree.WT / tdir, label)
    if perf and ok:
        feats = [x for f in PERF_FEATURES for x in ("--features", f)]
        rc = testpar.main(["--root", str(d), "--target-dir", str(worktree.WT / "target-verify-perf"), "--profile", "release",
                           "--report", str(reports / f"verify-perf-{short}.json"), *feats, *rest])
        ok = rc == 0
        if clippy and ok:
            label, cargs, tdir = CLIPPY_PASSES[1]
            ok = run_clippy(d, list(cargs), worktree.WT / tdir, label)
    if export and ok:
        ok = export_check(d, target)
    line = f"VERIFY {'OK' if ok else 'FAILED'} {short} in {time.time() - t0:.0f}s"
    (reports / f"verify-{short}.txt").write_text(line + "\n")
    print(line, flush=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
