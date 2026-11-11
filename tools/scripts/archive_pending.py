#!/usr/bin/env python3
"""
archive_pending.py - keeps docs/decisions/pending/ small (workflow review 2, 2026-11-10; called by land.py after the merges).

A pending decision file whose last commit is older than 7 days (and that is <= 8 KB: bigger ones are design docs, they stay for
a human to move to docs/extensions/) is appended to docs/decisions/archive/YYYY-MM.md (the month of its last commit) under a
`## <file name>` heading and `git rm`'d. `grep -rn WORD docs/decisions/` still finds it; the archive is read-denied for whole-file
reads (.claude/settings.json), so it costs no context.

  python -I tools/scripts/archive_pending.py [--dry-run] [--days 7] [--max-bytes 8192]
"""
import argparse
import datetime
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
PENDING = "docs/decisions/pending"
ARCHIVE = "docs/decisions/archive"
KEEP = {"README.md"}


def plan(entries, now, days=7, max_bytes=8192):
    """entries: [(name, size_bytes, commit_epoch or None)] -> [(name, 'YYYY-MM')] of the files to archive. Pure."""
    out = []
    for name, size, ts in sorted(entries):
        if name in KEEP or ts is None or size > max_bytes or not name.endswith(".md"):
            continue
        if now - ts > days * 86400:
            out.append((name, datetime.datetime.fromtimestamp(ts, datetime.timezone.utc).strftime("%Y-%m")))
    return out


def git(root, *a):
    p = subprocess.run(["git", *a], cwd=str(root), capture_output=True, text=True, encoding="utf-8", errors="replace")
    return p.returncode, p.stdout


def collect(root):
    """[(name, size, last-commit epoch)] of the tracked pending files (one `git log` per file: ~600 files, a few seconds)."""
    d = Path(root, PENDING)
    rc, out = git(root, "ls-files", "--", PENDING)
    entries = []
    for rel in out.split("\n"):
        f = Path(root, rel)
        if not rel.strip() or f.parent != d or not f.is_file():
            continue
        rc, t = git(root, "log", "-1", "--format=%ct", "--", rel)
        entries.append((f.name, f.stat().st_size, int(t.strip()) if rc == 0 and t.strip().isdigit() else None))
    return entries


def run(root=ROOT, now=None, days=7, max_bytes=8192, dry_run=False, say=print):
    """Archives the old files; returns the number moved. The caller commits (this stages with git add / git rm)."""
    now = now if now is not None else datetime.datetime.now(datetime.timezone.utc).timestamp()
    todo = plan(collect(root), now, days, max_bytes)
    if not todo or dry_run:
        say(f"archive_pending: {len(todo)} file(s) older than {days} days" + (" (dry run)" if dry_run else ""))
        return 0 if dry_run else len(todo)
    by_month = {}
    for name, month in todo:
        by_month.setdefault(month, []).append(name)
    for month, names in sorted(by_month.items()):
        ap = Path(root, ARCHIVE, f"{month}.md")
        ap.parent.mkdir(parents=True, exist_ok=True)
        text = ap.read_text(encoding="utf-8") if ap.exists() else f"# Decisions archive {month} (pending files moved by archive_pending.py)\n"
        for name in names:
            body = Path(root, PENDING, name).read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").rstrip("\n")
            text += f"\n\n<!-- file: {name} -->\n## {name}\n\n{body}\n"
        ap.write_text(text, encoding="utf-8")
        git(root, "add", "--", f"{ARCHIVE}/{month}.md")
        for name in names:
            git(root, "rm", "-q", "--", f"{PENDING}/{name}")
    say(f"archive_pending: moved {len(todo)} file(s) to {ARCHIVE}/")
    return len(todo)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--days", type=int, default=7)
    ap.add_argument("--max-bytes", type=int, default=8192)
    a = ap.parse_args(argv)
    run(ROOT, None, a.days, a.max_bytes, a.dry_run)
    return 0


if __name__ == "__main__":
    sys.exit(main())
