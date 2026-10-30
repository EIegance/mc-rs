#!/usr/bin/env python3
"""
land.py - land finished agent branches on main with ONE command and ONE final line.

    python -I tools/scripts/land.py [BRANCH ...] [--full [--full-both]] [--local|--remote] [--no-push] [--no-screens]
                                    [--no-verify] [--vm azure|oracle|aws] [--dry-run]

Two modes (docs/ref/WORKFLOW.md, "Landing"):
  default  the FAST land: merge, then the check on the merged main, push. No full verify, no screenshot gate. The check is
           skipped ("check OK (stamp)") when the merged tree already has a preland-ok stamp (a branch based on the current main,
           preland-ed clean and committed by its agent: the merged tree is the branch's tree). Otherwise it is
           `preland.py --quick --base origin/main --keep` on the VM (--vm, default azure: two full clippy passes and the tests of
           the touched crates there, so the PC stays free); when no VM answers, --local or MCR_LOCAL=1: `preland.py --quick --local
           --deps --base origin/main --keep` on the PC (PC mode: one clippy pass, the shipped feature set, and the release tests
           of the touched crates and their dependents, at below-normal priority in target/preland).
  --full   the FULL gate: verify with the shipped build only (release profile + perf-layer + export; one clippy pass) and ONE
           screenshot pass with the shipped feature set (perf-layer). --full-both (implies --full) restores both profiles, both
           clippy passes and both screenshot passes (plain, then perf-layer). Run it before every user build (`land.py --full`
           with no branch, then package_personal.py) and for parity / renderer core changes (docs/ref/PARITY.md). The verify
           runs on the VM (the screenshot pass stays on the PC: it needs the GPU); on this PC (verify.py, below-normal priority)
           only with --local, MCR_LOCAL=1 or when no VM answers; --remote forces the VM.

Steps (stops at the first failure; the full output of every step goes to <worktree.WT>/reports/land-<timestamp>.log):
  1 preconditions  main checkout, on `main`, tracked files clean, every BRANCH exists and has commits not on main
  2 merge          per branch `git merge --no-ff` ("Merge <branch>: <subject of its last non-merge commit>"); a conflict
                   is aborted and named. Then a pending decision note `docs/decisions/pending/worktree-agent-*.md` is
                   renamed to a slug of its first heading and committed ("docs: rename pending decision <slug>").
                   Right after each merge the branch's worktree golden overlay (<worktree>/oracle/golden-overlay) is
                   promoted into the main checkout's shared oracle/golden (golden_paths.promote: a golden replaces the
                   same name there, MANIFEST.sha256 merged); a promotion that fails stops the land
                   A merge that conflicts ONLY in GENERATED_FILES (docs/NOT_PORTED.md, docs/reports/np-triage.md) is
                   resolved: take ours, np_triage.py --write-not-ported, add, commit the merge
  2a regen-np      after all merges (also with no BRANCH): np_triage.py --write-not-ported; a change is committed as
                   "docs: regenerate NOT_PORTED" (so np_triage --check in verify passes)
  2b promote-vm    the same on each VM (remote.py promote_overlays: ~/mcwt/s-<worktree>/oracle/golden-overlay ->
                   ~/mc-rs/oracle/golden), for the merged worktrees and for every agent branch already merged into main
                   (also with no BRANCH); a VM that cannot be reached, or a snapshot a job still runs in, is only
                   reported (the overlay stays; `remote.py promote NAME --vm VM` later)
  3 clean-worktrees  clean_worktrees.py (merged worktrees + branches; locked worktrees of running agents are kept)
  4 vm-disk        (only with --full on a VM) free space on the VM; under 40 GB: remove the snapshots / targets of agents that
                   are not live local worktrees and the mutation build caches target8..target23, then remote.py clean;
                   still under 15 GB: fail
  4b vm-target     (fast mode, before the check) the check's target on the VM, ~/mcwt/target-s-<main checkout>: deleted when over
                   TARGET_CAP_GB (50 GiB); report only (an unreachable VM never fails the land)
  5 check          (fast mode) the stamp test, else preland.py as above; its last line must be PRELAND OK (skipped by --no-verify)
  5 verify         (--full) verify.py HEAD --perf-layer --export --release-only on the PC, or `remote.py verify HEAD --vm <vm>` with
                   the same flags (no --release-only with --full-both)      (skipped by --no-verify)
  5b verify-targets (--full, after the gate, success or failure) ~/mcwt/target-verify and target-verify-perf deleted on the VM;
                   report only
  6 screens        (--full) screens.py all with MCR_CLIENT_FEATURES=perf-layer (plain first with --full-both; MC_NO_FOCUS=1), only when
                   the diff to origin/main (to the pre-land HEAD without one) touches crates/client/, crates/mc-core/ or
                   tools/screens/; failed scenes are re-rendered once on their own (those that then pass are "flaky")
  7 push           git push origin main                                         (skipped by --no-push)
  clean-merged     remote.py clean_merged_agents on each VM of remote.AUTO_VMS (azure, oracle): removes the snapshots / targets of agents whose
                   branch is merged into main or gone. Runs at the START of every land (after the preconditions, before
                   the merges, so verify has the disk) and at the END (also when a step fails, e.g. verify; after
                   clean-worktrees, so landed agents have lost their worktree). An agent id with a local worktree is
                   always kept (a running agent may be merged at its tip). It only reports: an unreachable VM or a
                   failed cleanup never fails the land
With no BRANCH it verifies / screens / pushes the current main.

The last (and only) stdout line is `LANDED <sha>: <n> branch(es), check OK|verify OK, screens skipped|screens OK n/n [flaky: ...], pushed` or
`LAND FAILED at <step>: <reason> (log <path>)`. Exit code 0 / 1.
"""
import argparse
import datetime
import os
import re
import shlex
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import golden_paths  # noqa: E402
import preland  # noqa: E402
import worktree  # noqa: E402

ROOT = worktree.ROOT
SCRIPTS = Path(__file__).resolve().parent
TRAILER = "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
PENDING = "docs/decisions/pending"
SCREEN_PATHS = ("crates/client/", "crates/mc-core/", "tools/screens/")
VM_LOW_GB, VM_MIN_GB = 40, 15
# the fast check's target on the VM (~/mcwt/target-s-<main checkout>) is deleted before the check when bigger than this
# (GiB): sccache makes the rebuild cheap, and it grew to 114 GB in one day. The --full gate's verify targets are deleted after it.
TARGET_CAP_GB = 50
VERIFY_TARGETS = ("target-verify", "target-verify-perf")
# generated by np_triage.py --write-not-ported (docs/reports/np-triage.md is its copy): a merge conflict in these alone is
# resolved by regenerating, never by hand
GENERATED_FILES = ("docs/NOT_PORTED.md", "docs/reports/np-triage.md")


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
        self.merge_trees = []  # the tree hash of HEAD right after each branch's merge (before the decision rename)
        self.gate_vm = None  # --full: True when the verify runs on a VM (gate_remote)
        self.verify_note = "verify skipped"
        self.screens_note = "screens skipped"
        self.flaky = []
        self.promoted = 0  # golden overlay files promoted (PC + VMs)
        self.promote_dirs = []  # directory names of the merged branches' worktrees (-> VM snapshot names)
        self.promote_warn = []  # VMs / snapshots whose overlay was not promoted (kept there)
        self.clean_phase = None  # "start" / "end" while the clean-merged step runs
        self.cleaned_start = False  # the start clean-merged ran, so the end one is owed (also after a failure)
        self.regenerated = False  # step_regen_np committed a changed NOT_PORTED
        self.gate_started = False  # the --full verify ran (its VM targets are cleaned after it, also on failure)
        self._log =open(self.log_path, "w", encoding="utf-8", errors="replace")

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
    # a merge left on main by an earlier land that failed (its check said no) must never ride along with this land's push:
    # 2026-10-27 a --no-verify land pushed a failed land's merge with a red test. Plain coordinator commits are fine.
    # (a land with no BRANCH is the way to check + push a hand merge: allowed)
    if c.args.branches and not c.args.allow_ahead and c.git("rev-parse", "--verify", "--quiet", "refs/remotes/origin/main")[0] == 0:
        rc, out = c.git("rev-list", "--merges", "origin/main..HEAD")
        if rc == 0 and out.strip():
            raise Fail(s, f"main has {len(out.split())} unpushed merge(s) from an earlier land - reset to origin/main or pass --allow-ahead")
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


def conflict_is_generated(files):
    """True when a conflict names only generated files (GENERATED_FILES): those are regenerated, not merged by hand."""
    return bool(files) and all(f in GENERATED_FILES for f in files)


def existing_generated(c):
    return [f for f in GENERATED_FILES if (c.root / f).exists()]


def regenerate_np(c):
    """np_triage.py --write-not-ported (the hook `regen-np` replaces it in tests). --root is passed: the script's default
    root is its own checkout, not the one being landed."""
    c.run([sys.executable, "-I", SCRIPTS / "np_triage.py", "--root", str(c.root), "--write-not-ported"], check="regen-np")


def resolve_generated_conflict(c, b, files, msg):
    """A merge of branch b that conflicts ONLY in generated files: take ours, regenerate, add, and commit the merge.
    A failure aborts the merge (the tree is left as it was before b)."""
    try:
        c.git("checkout", "--ours", "--", *files, check="merge")
        c.hooks.get("regen-np", regenerate_np)(c)
        c.git("add", "--", *existing_generated(c), check="merge")
        c.git("commit", "-m", msg, check="merge")
    except Fail:
        c.git("merge", "--abort")
        raise
    c.say(f"[land] {b}: conflict only in generated {', '.join(files)}: took ours, regenerated, merged")


def step_merge(c):
    for b in c.args.branches:
        msg = f"Merge {b}: {branch_subject(c, b)}\n\n{TRAILER}"
        rc, out = c.git("merge", "--no-ff", "-m", msg, b)
        if rc != 0:
            files = c.git("diff", "--name-only", "--diff-filter=U")[1].split()
            if conflict_is_generated(files):
                resolve_generated_conflict(c, b, files, msg)
            else:
                c.git("merge", "--abort")
                if files:
                    raise Fail("merge", f"conflict merging {b} in: {', '.join(files)} (merge aborted)")
                raise Fail("merge", f"merging {b} failed: {last_line(out)}")
        c.merge_trees.append(c.git("rev-parse", "HEAD^{tree}")[1].strip())
        rename_pending(c, b)
        c.merged.append(b)
        c.hooks.get("promote", step_promote)(c, b)


def step_regen_np(c):
    """After all merges (also with no branch): regenerate the generated NOT_PORTED docs once, so np_triage --check in
    verify passes; a change is committed as "docs: regenerate NOT_PORTED". Nothing to commit = no commit."""
    c.hooks.get("regen-np", regenerate_np)(c)
    if not existing_generated(c) or not c.git("status", "--porcelain", "--", *existing_generated(c))[1].strip():
        return
    c.git("add", "--", *existing_generated(c), check="regen-np")
    if c.git("diff", "--cached", "--quiet")[0] == 0:  # only line endings differed: nothing staged
        return
    c.git("commit", "-m", f"docs: regenerate NOT_PORTED\n\n{TRAILER}", check="regen-np")
    c.regenerated = True


def branch_worktrees(c, b):
    """The worktree directories (Paths) with branch `b` checked out."""
    out = []
    for block in c.git("worktree", "list", "--porcelain")[1].split("\n\n"):
        lines = block.splitlines()
        if f"branch refs/heads/{b}" in lines:
            out += [Path(l[9:].strip()) for l in lines if l.startswith("worktree ")]
    return out


def step_promote(c, b):
    """Promotes the golden overlay of branch b's worktree (PC) into the shared dir, in the same step as its merge; the
    worktree's directory name is kept for the VMs (step_promote_vm). A branch whose worktree is gone is named after the
    agent worktree convention `worktree-agent-<id>` -> `agent-<id>`."""
    dirs = branch_worktrees(c, b)
    c.promote_dirs += [d.name for d in dirs] or ([b[len("worktree-"):]] if b.startswith("worktree-") else [])
    shared = golden_paths.shared_dir(c.root)
    for d in dirs:
        done, total, failed = golden_paths.promote(golden_paths.overlay_dir(d), shared)
        if done or failed:
            c.say(f"[land] golden overlay of {d.name}: promoted {len(done)} ({total / (1 << 20):.0f} MB): {', '.join(done[:30])}")
        c.promoted += len(done)
        if failed:
            raise Fail("goldens", f"{d.name}: could not promote {', '.join(f'{n} ({e})' for n, e in failed.items())} "
                                  f"(kept in {golden_paths.overlay_dir(d)}; the merge of {b} is done)")


def merged_agent_snaps(branch_names):
    """The VM snapshot names (remote.snapname_for of `agent-<id>`) of the agent branches `worktree-agent-<id>` in
    `branch_names` (the output of `git branch --merged main`). Other branches are skipped.
    >>> merged_agent_snaps(["main", "worktree-agent-ab12", "feat-x", "worktree-agent-"])
    ['s-agent-ab12']
    """
    import remote
    snaps = set()
    for b in branch_names:
        if b.startswith(remote.AGENT_BRANCH) and len(b) > len(remote.AGENT_BRANCH):
            snaps.add(remote.snapname_for("agent-" + b[len(remote.AGENT_BRANCH):]))
    return sorted(snaps)


def step_promote_vm(c):
    """Promotes the golden overlays of the merged agents' snapshots (~/mcwt/s-<worktree>/oracle/golden-overlay) into
    ~/mc-rs/oracle/golden on every VM: the worktrees of this land's branches, and every agent branch already merged into
    main (so a branch merged by hand, then a land with no branch, still promotes; a snapshot without an overlay is a no-op
    on the VM). A VM that cannot be reached or a snapshot a job still runs in is reported and kept (nothing deletes an
    overlay with files in it: clean_worktrees.py, remote.py clean, the vm-disk step); a failed promotion stops the land."""
    import remote
    merged = c.git("branch", "--merged", "main", "--format=%(refname:short)")[1].split()
    snaps = sorted({remote.snapname_for(n) for n in c.promote_dirs} | set(merged_agent_snaps(merged)))
    for vm in remote.AUTO_VMS:
        rc, lines = remote.promote_overlays(vm, snaps)
        for ln in lines:
            c.say(f"[land] {vm}: {ln}")
        if rc != 0:
            c.promote_warn.append(f"{vm} unreachable")
            continue
        for ln in lines:
            m = re.search(r"PROMOTED (\d+)", ln)
            if m:
                c.promoted += int(m.group(1))
            if ln.startswith("SKIPPED"):
                c.promote_warn.append(f"{vm} {ln.split(':')[0].split()[-1]} busy")
        bad = [ln for ln in lines if "FAILED" in ln]
        if bad:
            raise Fail("goldens", f"{vm}: {bad[0]} (overlay kept; retry: remote.py promote {' '.join(sorted(set(c.promote_dirs)))} --vm {vm})")


def goldens_note(c):
    """The part of the final line about the overlays: empty when there was nothing to promote."""
    parts = []
    if c.promoted:
        parts.append(f"golden overlays promoted ({c.promoted} files)")
    if c.promote_warn:
        parts.append("overlay NOT promoted: " + ", ".join(c.promote_warn))
    return ", ".join(parts)


def step_clean_worktrees(c):
    c.run([sys.executable, "-I", SCRIPTS / "clean_worktrees.py"], check="clean-worktrees")


def step_clean_merged(c):
    """remote.py clean_merged_agents on each VM, at the start and the end of a land (c.clean_phase says which). Report only:
    an unreachable VM, a failed cleanup or an exception is written to the log and the land goes on."""
    import remote
    for vm in remote.AUTO_VMS:
        try:
            rc, lines = remote.clean_merged_agents(vm, root=c.root)
        except (Exception, SystemExit) as e:  # remote.py exits on a git / ssh error: reported, never a failure of the land
            rc, lines = 1, [f"{vm}: merged agents not cleaned ({e})"]
        c.say(f"[land] clean-merged {c.clean_phase} (rc {rc})")
        for ln in lines:
            c.say(f"[land] {ln}")


def step_clean_branch_dirs(c):
    """After the push: the snapshot and target dirs of the branches this land merged (remote.clean_branch_dirs: exact names of
    worktree-<dir> branches) on the land's VM and on the other VMs that answer. Report only: the land is pushed already, so a
    failure is logged and the land stays LANDED."""
    import remote
    if not any(remote.branch_snap(b) for b in c.merged):
        return
    for vm in dict.fromkeys([c.args.vm, *remote.AUTO_VMS]):
        try:
            if vm_available(vm):
                rc, lines = remote.clean_branch_dirs(vm, c.merged)
            else:
                rc, lines = 255, [f"{vm}: does not answer, branch dirs not cleaned"]
        except (Exception, SystemExit) as e:  # remote.py exits on a git / ssh error: logged, never a failure of the land
            rc, lines = 1, [f"{vm}: branch dirs not cleaned ({e})"]
        c.say(f"[land] clean-branch-dirs {vm} (rc {rc})")
        for ln in lines:
            c.say(f"[land] {ln}")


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
  # a snapshot whose golden overlay holds files (unpromoted captures) is never removed here
  if [ -d "$d/oracle/golden-overlay" ] && [ ! -L "$d/oracle/golden-overlay" ] && [ -n "$(ls -A "$d/oracle/golden-overlay" 2>/dev/null)" ]; then echo "kept $d (unpromoted golden overlay)"; continue; fi
  if [ -e "$d/.git" ]; then git -C "$HOME/mc-rs" worktree remove --force "$d" 2>/dev/null || rm -rf "$d"; else rm -rf "$d"; fi
  echo "removed $d"
done
for n in $(seq 8 23); do [ -e "target$n" ] && rm -rf "target$n" && echo "removed target$n"; done
git -C "$HOME/mc-rs" worktree prune
"""


def vm_available(vm):
    """True when the VM answers ssh (one short try). Tests replace it."""
    return preland.vm_reachable([vm])


def gate_remote(c):
    """True when the check / the --full verify runs on the VM: --remote; else not with --local or MCR_LOCAL=1; else when the VM
    answers. The answer is asked once per land."""
    if c.gate_vm is None:
        if c.args.remote:
            c.gate_vm = True
        elif c.args.local or os.environ.get("MCR_LOCAL") == "1":
            c.gate_vm = False
        else:
            c.gate_vm = bool(vm_available(c.args.vm))
        c.say(f"[land] the check / verify runs {'on ' + c.args.vm if c.gate_vm else 'on this PC (below-normal priority)'}")
    return c.gate_vm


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
    flags = ["--perf-layer", "--export"] + ([] if c.args.full_both else ["--release-only"])
    if gate_remote(c):
        cmd = [sys.executable, "-I", SCRIPTS / "remote.py", "verify", "HEAD", "--vm", c.args.vm, *flags]
    else:  # verify.py lowers its own priority (testpar.lower_priority), so cargo and the tests run below normal
        cmd = [sys.executable, "-I", SCRIPTS / "verify.py", "HEAD", *flags]
    rc, out = c.run(cmd)
    ll = last_line(out)
    if rc != 0 or not ll.startswith("VERIFY OK"):
        raise Fail("verify", ll)
    c.verify_note = "verify OK"


TARGET_SIZE_SH = r"""
t="$HOME/mcwt/$NAME"
if [ -d "$t" ]; then echo "SIZE $(du -sk "$t" | cut -f1)"; else echo "SIZE 0"; fi
"""
REMOVE_TARGETS_SH = r"""
cd "$HOME/mcwt" 2>/dev/null || exit 0
for d in $NAMES; do
  [ -e "$d" ] || continue
  if in_use "$d"; then echo "kept $d (a running process uses it)"; continue; fi
  rm -rf "$d" && echo "removed $d"
done
"""


def parse_size_gb(text):
    """The `SIZE <KiB>` line of TARGET_SIZE_SH in GiB, or None when the VM did not answer with one."""
    m = re.search(r"^SIZE (\d+)\s*$", text, re.M)
    return int(m.group(1)) / (1 << 20) if m else None


def remove_vm_targets(c, remote, names):
    """Deletes the target dirs `names` of ~/mcwt on c.args.vm (one a running process uses is kept). Returns the output lines;
    raises RuntimeError when the VM cannot be reached or the script fails."""
    script = f"NAMES={shlex.quote(' '.join(names))}\n" + remote.IN_USE_SH + REMOVE_TARGETS_SH
    rc, out, err = remote.ssh(c.args.vm, "bash -s", stdin=script.encode(), check=False, retries=2)
    if rc != 0:
        raise RuntimeError(f"{'unreachable' if rc == 255 else f'ssh exit {rc}'}: {err.decode(errors='replace')[-200:].strip()}")
    return [ln.strip() for ln in out.decode(errors="replace").splitlines() if ln.strip()]


def step_vm_target(c):
    """The fast check's target on the VM, ~/mcwt/target-s-<main checkout>: above TARGET_CAP_GB it is deleted before the check,
    which rebuilds it. Report only: an unreachable VM, a failed delete or an exception is a line in the log, never a failed
    land."""
    import remote
    name = "target-" + remote.snapname_for(c.root.name)
    try:
        rc, out, _ = remote.ssh(c.args.vm, "bash -s", stdin=f"NAME={shlex.quote(name)}\n{TARGET_SIZE_SH}".encode(),
                                check=False, retries=2)
        size = parse_size_gb(out.decode(errors="replace")) if rc == 0 else None
        if size is None:
            why = "unreachable" if rc == 255 else (f"ssh exit {rc}" if rc else "no size line")
            c.say(f"[land] {c.args.vm}: {name} not checked ({why}); the check goes on")
            return
        c.say(f"[land] {c.args.vm}: {name} is {size:.1f} GB (cap {TARGET_CAP_GB} GB)")
        if size > TARGET_CAP_GB:
            for ln in remove_vm_targets(c, remote, [name]):
                c.say(f"[land] {c.args.vm}: {ln}")
    except (Exception, SystemExit) as e:
        c.say(f"[land] {c.args.vm}: {name} not cleaned ({e}); the check goes on")


def step_clean_verify_targets(c):
    """After the --full gate, success or failure: the VM's verify targets (verify.py's target-verify and -perf) are deleted.
    Report only."""
    import remote
    try:
        for ln in remove_vm_targets(c, remote, list(VERIFY_TARGETS)):
            c.say(f"[land] {c.args.vm}: {ln}")
    except (Exception, SystemExit) as e:
        c.say(f"[land] {c.args.vm}: verify targets not cleaned ({e})")


def check_tree(c):
    """The tree a preland-ok stamp would name for this land: the branch's tree for a land of one branch (HEAD right after its
    merge: the decision rename and the NOT_PORTED regeneration only touch docs), HEAD's tree for a land with no branch, None
    for several branches (their union was never checked as such)."""
    if len(c.args.branches) == 1 and len(c.merge_trees) == 1:
        return c.merge_trees[0]
    if not c.args.branches:
        return c.git("rev-parse", "HEAD^{tree}")[1].strip()
    return None


def step_check(c):
    """The fast land's check: skipped when the merged tree has a preland-ok stamp (preland.py wrote it for exactly this tree);
    else preland.py on the merged main against origin/main (the union of the merged branches): PC mode with the dependents of
    the touched crates when no VM is used (--local, MCR_LOCAL=1, no VM answers), else the VM mode (`--vm`, default azure)."""
    tree = check_tree(c)
    if preland.has_stamp(tree, c.report_dir):
        c.say(f"[land] preland-ok stamp for tree {tree}: the check is skipped")
        c.verify_note = "check OK (stamp)"
        return
    mode = ["--vm", c.args.vm] if gate_remote(c) else ["--local", "--deps"]
    rc, out = c.run([sys.executable, "-I", SCRIPTS / "preland.py", "--quick", *mode, "--base", "origin/main", "--keep"])
    ll = last_line(out)
    if rc != 0 or not ll.startswith("PRELAND OK"):
        raise Fail("check", ll)
    c.verify_note = "check OK"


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
    # --full is the build gate: it always renders (with no branch the diff to origin/main is empty, and the gate still
    # has to cover everything the fast lands pushed since the last build)
    if not c.args.full and not any(p.startswith(SCREEN_PATHS) for p in changed_paths(c)):
        c.screens_note = "screens not needed"
        return
    if c.args.full_both:
        screens_pass(c, "screens", "")
    total = screens_pass(c, "screens (perf-layer)", "perf-layer")
    c.screens_note = f"screens OK {total}/{total}" + (f" [flaky: {', '.join(c.flaky)}]" if c.flaky else "")


def step_push(c):
    c.git("push", "origin", "main", check="push")


STEPS = [
    ("promote-vm", step_promote_vm, lambda c: True),
    ("clean-worktrees", step_clean_worktrees, lambda c: bool(c.merged)),
    ("vm-disk", step_vm_disk, lambda c: c.args.full and not c.args.no_verify and gate_remote(c)),
    ("vm-target", step_vm_target, lambda c: not c.args.full and not c.args.no_verify and gate_remote(c)),
    ("check", step_check, lambda c: not c.args.full and not c.args.no_verify),
    ("verify", step_verify, lambda c: c.args.full and not c.args.no_verify),
    ("screens", step_screens, lambda c: c.args.full and not c.args.no_screens),
    ("push", step_push, lambda c: not c.args.no_push),
    ("clean-branch-dirs", step_clean_branch_dirs, lambda c: not c.args.no_push and bool(c.merged)),
]


def final_line(c, ok, err=None):
    if not ok:
        return f"LAND FAILED at {err.step}: {err.reason} (log {c.log_path})"
    sha = c.git("rev-parse", "--short", "HEAD")[1].strip()
    n = len(c.merged)
    goldens = goldens_note(c)
    return (f"LANDED {sha}: {n} branch(es), {c.verify_note}, {c.screens_note}, " + (goldens + ", " if goldens else "") +
            f"{'not pushed' if c.args.no_push else 'pushed'}")


def parse_args(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("branches", nargs="*")
    ap.add_argument("--allow-ahead", action="store_true", help="land on top of unpushed merges already on main (normally refused)")
    ap.add_argument("--full", action="store_true", help="the full gate: verify (release + perf-layer + export) + one screenshot pass")
    ap.add_argument("--full-both", action="store_true", help="--full with both profiles, both clippy passes and both screenshot passes")
    ap.add_argument("--local", action="store_true", help="run the check / the --full verify on this PC even when a VM answers")
    ap.add_argument("--remote", action="store_true", help="run the check (fast land) and the --full verify on the VM even when MCR_LOCAL=1 or none answers (then it fails)")
    ap.add_argument("--no-push", action="store_true")
    ap.add_argument("--no-screens", action="store_true")
    ap.add_argument("--no-verify", action="store_true")
    ap.add_argument("--vm", choices=["azure", "oracle", "aws"], default="azure")
    ap.add_argument("--dry-run", action="store_true")
    a = ap.parse_args(argv)
    a.branches = list(dict.fromkeys(a.branches))
    if a.full_both:
        a.full = True
    return a


def run(argv, root=ROOT, report_dir=None, hooks=None):
    """Runs everything; returns (the final line, exit code). hooks replaces the steps by name (tests)."""
    args = parse_args(argv)
    c = Ctx(args, root, report_dir or worktree.WT / "reports", hooks)
    try:
        step_preconditions(c)
        if args.dry_run:
            names = ["merge " + b for b in args.branches] + [n for n, _, on in STEPS if on(c) or (n == "clean-worktrees" and args.branches)]
            c.say("dry run, would: " + "; ".join(names))
            return f"LAND DRY-RUN: {len(args.branches)} branch(es); would run: {', '.join(names) or 'nothing'} (log {c.log_path})", 0
        clean_merged(c, "start")
        c.hooks.get("merge", step_merge)(c)
        c.hooks.get("regen-np-commit", step_regen_np)(c)
        for name, fn, on in STEPS:
            if on(c):
                c.say(f"==== {name}")
                if name == "verify":
                    c.gate_started = True
                c.hooks.get(name, fn)(c)
        return final_line(c, True), 0
    except Fail as e:
        c.say(f"FAILED {e}")
        return final_line(c, False, e), 1
    finally:
        if c.gate_started and c.gate_vm:  # the --full gate ran on the VM: its verify targets go, success or failure
            c.hooks.get("clean-verify-targets", step_clean_verify_targets)(c)
        if c.cleaned_start:  # the end clean-merged also runs when a step failed (verify), never on a dry run
            clean_merged(c, "end")
        c.close()


def clean_merged(c, phase):
    """The clean-merged step (hook name "clean-merged"), tagged with its phase for the log."""
    c.clean_phase = phase
    if phase == "start":
        c.cleaned_start = True
    c.hooks.get("clean-merged", step_clean_merged)(c)


LOCK = Path("U:/mcwt/reports/land.lock")


def _pid_alive(pid):
    """True when a process with this pid is still running (Windows OpenProcess + exit code)."""
    import ctypes
    k = ctypes.windll.kernel32
    h = k.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
    if not h:
        return False
    code = ctypes.c_ulong()
    ok = k.GetExitCodeProcess(h, ctypes.byref(code))
    k.CloseHandle(h)
    return bool(ok) and code.value == 259  # STILL_ACTIVE


def main(argv):
    # one land at a time: queued lands (`until ...; land.py`) start as soon as the previous one ends, even when it failed
    try:
        other = int(LOCK.read_text().strip())
    except (OSError, ValueError):
        other = 0
    if other and other != os.getpid() and _pid_alive(other):
        print(f"LAND FAILED at lock: another land.py (pid {other}) is running; land one branch set at a time")
        return 1
    LOCK.parent.mkdir(parents=True, exist_ok=True)
    LOCK.write_text(str(os.getpid()))
    try:
        line, rc = run(argv)
    finally:
        try:
            if LOCK.read_text().strip() == str(os.getpid()):
                LOCK.unlink()
        except OSError:
            pass
    print(line)
    return rc


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
