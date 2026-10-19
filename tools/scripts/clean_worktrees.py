#!/usr/bin/env python3
"""
clean_worktrees.py - delete finished agent worktrees safely (they grow to 6-20 GB each: their own target/).

A worktree is deleted only when its branch is merged into main and it has no uncommitted tracked changes. Junctions
inside it (worktree.py LINKS: oracle/golden, vendor-private, reference, tools/rust, tools/jdk, tools/bin) are removed
FIRST, without following them, and the deletion only starts when none is left - a recursive delete through a junction
once wiped the main tree's goldens (2026-10-14). A worktree whose oracle/golden-overlay still holds files (captures land.py
has not promoted) is kept. Then the branch is deleted and `git worktree prune` runs.

Usage: python -I tools/scripts/clean_worktrees.py [--dry-run] [--also-unmerged-empty]
"""
import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
WT = ROOT / ".claude" / "worktrees"


def git(*a, cwd=ROOT):
    return subprocess.run(["git", *a], cwd=cwd, capture_output=True, text=True)


def links_in(d):
    """Every junction / symlink under d, found without descending into them."""
    found = []
    for top, dirs, files in os.walk(d, followlinks=False):
        for name in list(dirs):
            p = os.path.join(top, name)
            if os.path.islink(p) or os.path.isjunction(p):
                found.append(p)
                dirs.remove(name)
        for name in files:
            p = os.path.join(top, name)
            if os.path.islink(p):
                found.append(p)
    return found


def long_path(p):
    p = os.path.abspath(p)
    return "\\\\?\\" + p if os.name == "nt" and not p.startswith("\\\\?\\") else p


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--dry-run", action="store_true")
    a = ap.parse_args(argv)
    if not WT.is_dir():
        print("[clean] no .claude/worktrees")
        return 0
    branch_of, locked = {}, set()
    for block in git("worktree", "list", "--porcelain").stdout.split("\n\n"):
        lines = dict(l.split(" ", 1) for l in block.splitlines() if " " in l)
        if "worktree" in lines and "branch" in lines:
            branch_of[os.path.normcase(os.path.abspath(lines["worktree"]))] = lines["branch"].removeprefix("refs/heads/")
        # a running agent's worktree is locked (a fresh one has no commits yet and would look merged): never touch it
        if "worktree" in lines and any(l == "locked" or l.startswith("locked ") for l in block.splitlines()):
            locked.add(os.path.normcase(os.path.abspath(lines["worktree"])))
    freed = 0
    for d in sorted(p for p in WT.iterdir() if p.is_dir()):
        br = branch_of.get(os.path.normcase(str(d.resolve())))
        if os.path.normcase(str(d.resolve())) in locked:
            print(f"[clean] keep {d.name}: locked (an agent is working in it)")
            continue
        # 2026-10-19: a just-started agent's worktree can be unlocked for a moment and has no commits yet (looks merged):
        # keep a worktree created in the last 3 hours whose branch tip lies on main's first-parent line (it never committed:
        # a starting agent); a landed branch is merged with --no-ff, so its tip is only a merge's second parent
        import time
        tip = git("rev-parse", br).stdout.strip() if br else ""
        if tip and time.time() - d.stat().st_ctime < 3 * 3600 \
                and tip in git("rev-list", "--first-parent", "-n", "400", "main").stdout.split():
            print(f"[clean] keep {d.name}: created less than 3 h ago with no commits of its own (a starting agent)")
            continue
        if br and git("merge-base", "--is-ancestor", br, "main").returncode != 0:
            print(f"[clean] keep {d.name}: branch {br} is not merged into main")
            continue
        dirty = [l for l in git("status", "--porcelain", cwd=d).stdout.splitlines() if not l.startswith("??")] if br else []
        if dirty:
            print(f"[clean] keep {d.name}: {len(dirty)} uncommitted change(s)")
            continue
        ov = d / "oracle" / "golden-overlay"  # the worktree's own captures (golden_paths.py): land.py promotes them first
        if ov.is_dir() and any(ov.iterdir()):
            print(f"[clean] keep {d.name}: unpromoted golden overlay (python -I tools/scripts/golden_paths.py promote {ov} <main>/oracle/golden)")
            continue
        size = sum(f.stat().st_size for f in d.rglob("*") if f.is_file() and not f.is_symlink()) if not links_in(d) else 0
        if a.dry_run:
            print(f"[clean] would delete {d.name} (branch {br}, {len(links_in(d))} links)")
            continue
        for link in links_in(d):
            os.rmdir(link) if os.path.isjunction(link) else os.unlink(link)
        left = links_in(d)
        if left:
            print(f"[clean] keep {d.name}: {len(left)} link(s) could not be removed: {left[:3]}")
            continue
        size = size or sum(f.stat().st_size for f in d.rglob("*") if f.is_file())
        git("worktree", "unlock", str(d))
        shutil.rmtree(long_path(d), ignore_errors=True)
        if br:
            git("branch", "-D", br)
        freed += size
        print(f"[clean] deleted {d.name} ({size / (1 << 30):.1f} GB){' + branch ' + br if br else ''}")
    git("worktree", "prune")
    print(f"[clean] freed {freed / (1 << 30):.1f} GB")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
