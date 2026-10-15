#!/usr/bin/env python3
"""
land.py - land finished agent branches on main with ONE command and ONE final line.

    python -I tools/scripts/land.py [BRANCH ...] [--no-push] [--no-screens] [--no-verify] [--vm gcp|oracle] [--dry-run]

Steps (stops at the first failure; the full output of every step goes to <worktree.WT>/reports/land-<timestamp>.log):
  1 preconditions  main checkout, on `main`, tracked files clean, every BRANCH exists and has commits not on main
  2 merge          per branch `git merge --no-ff` ("Merge <branch>: <subject of its last non-merge commit>"); a conflict
                   is aborted and named. Then a pending decision note `docs/decisions/pending/worktree-agent-*.md` is
                   renamed to a slug of its first heading and committed ("docs: rename pending decision <slug>").
  3 clean-worktrees  clean_worktrees.py (merged worktrees + branches; locked worktrees of running agents are kept)
  4 vm-disk        (only when verifying) free space on the VM; under 40 GB: remove the snapshots / targets of agents that
                   are not live local worktrees and the mutation build caches target8..target23, then remote.py clean;
                   still under 15 GB: fail
  5 verify         remote.py verify HEAD --vm <vm> --perf-layer --export      (skipped by --no-verify)
  6 screens        screens.py all, then again with MCR_CLIENT_FEATURES=perf-layer (both with MC_NO_FOCUS=1), only when
                   the diff to origin/main (to the pre-land HEAD without one) touches crates/client/, crates/mc-core/ or
                   tools/screens/; failed scenes are re-rendered once on their own (those that then pass are "flaky")
  7 push           git push origin main                                         (skipped by --no-push)
With no BRANCH it verifies / screens / pushes the current main.

The last (and only) stdout line is `LANDED <sha>: <n> branch(es), verify OK, screens OK n/n [flaky: ...], pushed` or
`LAND FAILED at <step>: <reason> (log <path>)`. Exit code 0 / 1.
"""
import argparse
import datetime
import os
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import worktree  # noqa: E402

ROOT = worktree.ROOT
SCRIPTS = Path(__file__).resolve().parent
TRAILER = "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
PENDING = "docs/decisions/pending"
SCREEN_PATHS = ("crates/client/", "crates/mc-core/", "tools/screens/")
VM_LOW_GB, VM_MIN_GB = 40, 15


class Fail(Exception):
    def __init__(self, step, reason):
        super().__init__(f"{step}: {reason}")
        self.step, self.reason = step, reason


class Ctx:
    """Everything a step needs; hooks (a dict name -> callable(ctx)) replace the external steps in tests."""

    def __init__(self, args, root, report_dir, hooks=None):
        self.args, self.root = args, Path(root)
        self.report_dir = Path(report_dir)
        self.report_dir.mkdir(parents=True, exist_ok=True)
        self.log_path = self.report_dir / f"land-{datetime.datetime.now():%Y%m%d-%H%M%S}.log"
        self.hooks = hooks or {}
        self.pre_head = None
        self.merged = []
        self.verify_note = "verify skipped"
        self.screens_note = "screens skipped"
        self.flaky = []
        self._log = open(self.log_path, "w", encoding="utf-8", errors="replace")

    def say(self, text=""):
        self._log.write(text + "\n")
        self._log.flush()

    def close(self):
        self._log.close()

    def run(self, cmd, env=None, cwd=None, check=None):
        """Runs cmd (a list), appends '$ cmd' and the full output to the log; returns (rc, output)."""
        self.say("$ " + " ".join(str(c) for c in cmd))
        p = subprocess.run([str(c) for c in cmd], cwd=str(cwd or self.root), capture_output=True,
                           env={**os.environ, **(env or {})})
        out = (p.stdout + p.stderr).decode("utf-8", "replace")
        self.say(out.rstrip())
        self.say(f"[rc {p.returncode}]")
        if check and p.returncode != 0:
            raise Fail(check, f"`{' '.join(str(c) for c in cmd[:4])}` exited {p.returncode}: {last_line(out)}")
        return p.returncode, out

    def git(self, *a, check=None):
        return self.run(["git", *a], check=check)


def last_line(text):
    lines = [l.strip() for l in text.splitlines() if l.strip()]
    return lines[-1] if lines else "no output"


def slugify(title):
    t = re.sub(r"^#+\s*", "", title.strip())
    t = re.sub(r"^D-pending:\s*", "", t, flags=re.I)
    return re.sub(r"[^a-z0-9]+", "-", t.lower()).strip("-")[:60].strip("-")


# ------------------------------------------------------------------ steps
def step_preconditions(c):
    s = "preconditions"
    rc, out = c.git("rev-parse", "--git-dir", "--git-common-dir")
    gd = out.split()
    if rc != 0 or len(gd) < 2:
        raise Fail(s, "not a git repository")
    if (c.root / gd[0]).resolve() != (c.root / gd[1]).resolve():
        raise Fail(s, "not the main checkout (this is a linked worktree)")
    rc, out = c.git("rev-parse", "--abbrev-ref", "HEAD")
    if out.strip() != "main":
        raise Fail(s, f"on branch {out.strip()!r}, not main")
    rc, out = c.git("status", "--porcelain", "--untracked-files=no")
    if out.strip():
        raise Fail(s, "working tree not clean: " + ", ".join(l[3:] for l in out.splitlines()[:5]))
    for b in c.args.branches:
        rc, _ = c.git("rev-parse", "--verify", "--quiet", f"refs/heads/{b}")
        if rc != 0:
            raise Fail(s, f"branch {b} does not exist")
        rc, out = c.git("rev-list", "--count", f"main..{b}")
        if rc != 0 or int(out.strip() or 0) == 0:
            raise Fail(s, f"branch {b} has no commits that are not on main")
    c.pre_head = c.git("rev-parse", "HEAD")[1].strip()


def branch_subject(c, b):
    rc, out = c.git("log", "--no-merges", "-1", "--format=%s", f"main..{b}")
    if not out.strip():
        rc, out = c.git("log", "-1", "--format=%s", b)
    return out.strip()


def rename_pending(c, branch):
    d = c.root / PENDING
    slugs = []
    for f in sorted(d.glob("worktree-agent-*.md")) if d.is_dir() else []:
        title = next((l for l in f.read_text(encoding="utf-8", errors="replace").splitlines() if l.lstrip().startswith("#")), "")
        slug = slugify(title)
        if not slug:
            c.say(f"[land] {f.name}: no heading to name it after, left as is")
            continue
        target, n = d / f"{slug}.md", 2
        while target.exists():
            target, n = d / f"{slug}-{n}.md", n + 1
        c.git("mv", f"{PENDING}/{f.name}", f"{PENDING}/{target.name}", check="merge")
        slugs.append(target.stem)
    if slugs:
        c.git("commit", "-m", f"docs: rename pending decision {', '.join(slugs)}\n\n{TRAILER}", check="merge")


def step_merge(c):
    for b in c.args.branches:
        msg = f"Merge {b}: {branch_subject(c, b)}\n\n{TRAILER}"
        rc, out = c.git("merge", "--no-ff", "-m", msg, b)
        if rc != 0:
            files = c.git("diff", "--name-only", "--diff-filter=U")[1].split()
            c.git("merge", "--abort")
            if files:
                raise Fail("merge", f"conflict merging {b} in: {', '.join(files)} (merge aborted)")
            raise Fail("merge", f"merging {b} failed: {last_line(out)}")
        rename_pending(c, b)
        c.merged.append(b)


def step_clean_worktrees(c):
    c.run([sys.executable, "-I", SCRIPTS / "clean_worktrees.py"], check="clean-worktrees")


def live_agent_ids(c):
    ids = []
    for block in c.git("worktree", "list", "--porcelain")[1].split("\n\n"):
        for l in block.splitlines():
            if l.startswith("worktree "):
                name = Path(l[9:].strip()).name
                if name.startswith("agent-"):
                    ids.append(name[len("agent-"):])
    return ids


VM_CLEAN = r"""
cd "$HOME/mcwt" 2>/dev/null || exit 0
for d in target-s-agent-* s-agent-*; do
  [ -e "$d" ] || continue
  id="${d#target-s-agent-}"; id="${id#s-agent-}"
  case " $LIVE " in *" $id "*) continue;; esac
  if [ -e "$d/.git" ]; then git -C "$HOME/mc-rs" worktree remove --force "$d" 2>/dev/null || rm -rf "$d"; else rm -rf "$d"; fi
  echo "removed $d"
done
for n in $(seq 8 23); do [ -e "target$n" ] && rm -rf "target$n" && echo "removed target$n"; done
git -C "$HOME/mc-rs" worktree prune
"""


def vm_free_gb(c, remote):
    _, out, _ = remote.ssh(c.args.vm, 'df -BG --output=avail "$HOME" | tail -1')
    m = re.search(r"(\d+)", out.decode())
    if not m:
        raise Fail("vm-disk", f"cannot read free space on {c.args.vm}: {out.decode()!r}")
    return int(m.group(1))


def step_vm_disk(c):
    import contextlib
    import io
    import remote
    free = vm_free_gb(c, remote)
    c.say(f"[land] {c.args.vm}: {free} GB free")
    if free >= VM_LOW_GB:
        return
    live = " ".join(live_agent_ids(c))
    _, out, _ = remote.ssh(c.args.vm, "LIVE=%s bash -s" % repr(live), stdin=VM_CLEAN.encode())
    c.say(out.decode())
    buf = io.StringIO()
    with contextlib.redirect_stdout(buf):
        remote.cmd_clean(argparse.Namespace(vm=c.args.vm, days=3, full=False))
    c.say(buf.getvalue())
    free = vm_free_gb(c, remote)
    c.say(f"[land] {c.args.vm}: {free} GB free after cleaning")
    if free < VM_MIN_GB:
        raise Fail("vm-disk", f"{c.args.vm} has only {free} GB free after cleaning (need {VM_MIN_GB})")


def step_verify(c):
    rc, out = c.run([sys.executable, "-I", SCRIPTS / "remote.py", "verify", "HEAD", "--vm", c.args.vm, "--perf-layer", "--export"])
    ll = last_line(out)
    if rc != 0 or not ll.startswith("VERIFY OK"):
        raise Fail("verify", ll)
    c.verify_note = "verify OK"


def changed_paths(c):
    base = c.pre_head
    if c.git("rev-parse", "--verify", "--quiet", "refs/remotes/origin/main")[0] == 0:
        base = "origin/main"
    rc, out = c.git("diff", "--name-only", base, "HEAD")
    return out.split() if rc == 0 else []


def screens_line(text):
    """The verdict line of a screens.py run; cargo's stderr can follow it in the captured output."""
    lines = [l.strip() for l in text.splitlines() if l.strip().startswith("SCREENS ")]
    return lines[-1] if lines else last_line(text)


def parse_screens(line):
    """-> (ok, total, failed names)"""
    m = re.match(r"SCREENS OK (\d+)/(\d+)", line)
    if m:
        return True, int(m.group(2)), []
    m = re.match(r"SCREENS FAILED (\d+) of (\d+): (.*)", line)
    if m:
        return False, int(m.group(2)), [n.strip() for n in m.group(3).split(",") if n.strip()]
    return False, 0, []


def screens_pass(c, label, features):
    env = {"MC_NO_FOCUS": "1"}
    if features:
        env["MCR_CLIENT_FEATURES"] = features
    screens = SCRIPTS / "screens.py"
    rc, out = c.run([sys.executable, "-I", screens, "all"], env=env)
    ok, total, bad = parse_screens(screens_line(out))
    if ok and rc == 0:
        return total
    if not bad:
        raise Fail("screens", f"{label}: {screens_line(out)}")
    c.say(f"[land] {label}: re-rendering {', '.join(bad)} on their own")
    rc, out2 = c.run([sys.executable, "-I", screens, "all", *bad], env=env)
    ok2, _, bad2 = parse_screens(screens_line(out2))
    if not (ok2 and rc == 0):
        raise Fail("screens", f"{label}: {', '.join(bad2 or bad)} differ" + (" (also on the re-render)" if bad2 else ""))
    c.flaky += [n for n in bad if n not in c.flaky]
    return total


def step_screens(c):
    if not any(p.startswith(SCREEN_PATHS) for p in changed_paths(c)):
        c.screens_note = "screens not needed"
        return
    total = screens_pass(c, "screens", "")
    screens_pass(c, "screens (perf-layer)", "perf-layer")
    c.screens_note = f"screens OK {total}/{total}" + (f" [flaky: {', '.join(c.flaky)}]" if c.flaky else "")


def step_push(c):
    c.git("push", "origin", "main", check="push")


STEPS = [
    ("clean-worktrees", step_clean_worktrees, lambda c: bool(c.merged)),
    ("vm-disk", step_vm_disk, lambda c: not c.args.no_verify),
    ("verify", step_verify, lambda c: not c.args.no_verify),
    ("screens", step_screens, lambda c: not c.args.no_screens),
    ("push", step_push, lambda c: not c.args.no_push),
]


def final_line(c, ok, err=None):
    if not ok:
        return f"LAND FAILED at {err.step}: {err.reason} (log {c.log_path})"
    sha = c.git("rev-parse", "--short", "HEAD")[1].strip()
    n = len(c.merged)
    return (f"LANDED {sha}: {n} branch(es), {c.verify_note}, {c.screens_note}, "
            f"{'not pushed' if c.args.no_push else 'pushed'}")


def parse_args(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("branches", nargs="*")
    ap.add_argument("--no-push", action="store_true")
    ap.add_argument("--no-screens", action="store_true")
    ap.add_argument("--no-verify", action="store_true")
    ap.add_argument("--vm", choices=["gcp", "oracle"], default="gcp")
    ap.add_argument("--dry-run", action="store_true")
    a = ap.parse_args(argv)
    a.branches = list(dict.fromkeys(a.branches))
    return a


def run(argv, root=ROOT, report_dir=None, hooks=None):
    """Runs everything; returns (the final line, exit code). hooks replaces the steps by name (tests)."""
    args = parse_args(argv)
    c = Ctx(args, root, report_dir or worktree.WT / "reports", hooks)
    try:
        step_preconditions(c)
        if args.dry_run:
            names = ["merge " + b for b in args.branches] + [n for n, _, _ in STEPS if _enabled(c, n)]
            c.say("dry run, would: " + "; ".join(names))
            return f"LAND DRY-RUN: {len(args.branches)} branch(es); would run: {', '.join(names) or 'nothing'} (log {c.log_path})", 0
        c.hooks.get("merge", step_merge)(c)
        for name, fn, on in STEPS:
            if on(c):
                c.say(f"==== {name}")
                c.hooks.get(name, fn)(c)
        return final_line(c, True), 0
    except Fail as e:
        c.say(f"FAILED {e}")
        return final_line(c, False, e), 1
    finally:
        c.close()


def _enabled(c, name):
    if name == "clean-worktrees":
        return bool(c.args.branches)
    return {"vm-disk": not c.args.no_verify, "verify": not c.args.no_verify,
            "screens": not c.args.no_screens, "push": not c.args.no_push}[name]


def main(argv):
    line, rc = run(argv)
    print(line)
    return rc


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
