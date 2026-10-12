#!/usr/bin/env python3
"""
verify.py - the pre-merge check of a commit, on a snapshot of it: a worktree at the revision (worktree.py), its own
target directory, the whole test suite in parallel for the profiles checked and release (testpar.py), and clippy.
The main tree stays free for editing while it runs.

Usage:
  python -I tools/scripts/verify.py [REV]          default HEAD
  python -I tools/scripts/verify.py REV --no-clippy -k oracle_breed

Writes U:/mcwt/reports/verify-<short rev>.txt (+ .json); prints "VERIFY OK <rev>" or "VERIFY FAILED <rev>" last.
"""
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import testpar  # noqa: E402
import worktree  # noqa: E402


def main(argv):
    rev = argv[0] if argv and not argv[0].startswith("-") else "HEAD"
    rest = argv[1:] if argv and not argv[0].startswith("-") else argv
    clippy = "--no-clippy" not in rest
    rest = [a for a in rest if a != "--no-clippy"]
    commit = worktree.rev_parse(rev)
    short = commit[:8]
    testpar.lower_priority()
    t0 = time.time()
    d = worktree.prepare("verify", commit)
    target = worktree.WT / "target-verify"
    reports = worktree.WT / "reports"
    reports.mkdir(parents=True, exist_ok=True)
    print(f"[verify] {short} in {d} (target {target})", flush=True)
    rc = testpar.main(["--root", str(d), "--target-dir", str(target), "--report", str(reports / f"verify-{short}.json"), *rest])
    clippy_ok = True
    if clippy and rc == 0:
        env = testpar.cargo_env()
        p = subprocess.run([testpar.cargo_exe(env), "clippy", "--workspace", "--release", "--tests", "--target-dir",
                            str(worktree.WT / "target-clippy"), "--", "-D", "warnings"],
                           cwd=d, env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
        clippy_ok = p.returncode == 0
        if not clippy_ok:
            print(p.stdout[-3000:] + p.stderr[-3000:])
        print(f"[verify] clippy {'clean' if clippy_ok else 'FAILED'}", flush=True)
    ok = rc == 0 and clippy_ok
    line = f"VERIFY {'OK' if ok else 'FAILED'} {short} in {time.time() - t0:.0f}s"
    (reports / f"verify-{short}.txt").write_text(line + "\n")
    print(line, flush=True)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
