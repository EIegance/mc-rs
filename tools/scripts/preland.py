#!/usr/bin/env python3
"""
preland.py - the check an agent runs before it reports, so the land (land.py + verify.py) does not fail on trivia.

Six land failures in one day were all things this catches: a clippy lint that only shows with `--features client/vulkan`,
a test sample file that changed without the launcher test that also reads it, a real-clock test that was flaky on the
loaded VM, a fixed port that clashed. It runs, on the work in this checkout (committed and uncommitted):

  clippy   on a VM (`remote.py clippy`, --vm auto). With --quick (the agents' check) ONE pass, the shipped feature set
           (verify.PERF_FEATURES: mc-server/perf-layer + client/perf-layer + client/vulkan, --all-targets), over the touched
           crates only (`-p NAME ...`). Without --quick, or with --full-clippy (land.py's check), the passes verify.py runs
           (verify.CLIPPY_PASSES: default features and the perf-layer set, both over the whole workspace);
  tests    of the crates the branch touched (`git diff --name-only <merge-base with main>` plus untracked files, mapped to
           crates) AND of every crate that depends on them, and of every crate whose sources mention a changed non-source
           file (a changed crates/client/testdata/x.txt pulls in the launcher test that include_str!s it). A root Cargo.toml,
           rust-toolchain or .cargo change selects the whole workspace; a Cargo.lock change selects the crates whose resolved
           dependency graph changed (lock_selection; the whole workspace when the lock cannot be compared). The crates whose
           sources mention a golden (reads_goldens) run on a VM that holds the goldens (`remote.py test`, --vm auto: Oracle);
           the others run with --no-goldens, so they can go to the other VM (--vm auto: Oracle first). A whole-workspace run
           needs the goldens;
  python   the tools/scripts/test_*.py of every changed script (or of a module it imports / a file it reads), locally;
  np       np_triage.py --check against the freshly generated NOT_PORTED table (the coordinator regenerates the committed
           one at the land, so a stale table is only a note), which still catches a stale tools/scripts/np_kept.txt line.
  flake    (VM mode) the `#[test]` fns NEW or CHANGED on the branch (flake_gate.py: a body that differs from the merge base) run
           3 times each on the VM; a failed run prints `FLAKY: <test> passed k/3` and fails the run. A test on
           tools/flaky_tests.txt (known-flaky timing and port tests) that fails is re-run once, alone: `RETRIED` when it passes.

Nothing runs for a part the branch does not touch (a tools-only branch skips clippy and the Rust tests). The clippy and the
test jobs run on the VMs at the same time. When the jobs are done, this checkout's agent target dirs are deleted on each VM
they used (`remote.py clean-agent`; --keep leaves them). The last line is `PRELAND OK ...` or `PRELAND FAILED: <reasons>`;
exit status 0/1.

PC mode (--local, or with env MCR_LOCAL=1, never chosen just because no VM answers; an explicit
`--vm NAME` or `--remote` offloads as above): everything runs on this PC at below-normal priority (BELOW_NORMAL_PRIORITY_CLASS
on Windows, nice 10 elsewhere) under one machine-wide heavy slot, in the persistent target dir <checkout>/target/preland (never
deleted: the next run is incremental). ONE clippy pass, the shipped feature set (verify.PERF_FEATURES, --all-targets), over the
touched crates only (`-p NAME ...`); the release tests of the touched crates only. `--deps` adds the dependents of the touched
crates to both (land.py's check on the merged main uses it). Python tests and the np check are the same as above.

Stamp: when the run passes on a clean, committed checkout it writes <reports>/preland-ok/<git tree hash of HEAD>.txt (not on a
dirty tree, a dry run or --no-remote). land.py skips its check when the merged tree has a stamp.

Usage:
  python -I tools/scripts/preland.py [--vm auto|civo|oracle] [--base main] [--quick [--full-clippy]] [--dry-run] [--no-remote] [--keep]
                                      [--crate NAME ...] [--profiles checked,release] [--local|--remote] [--deps]
  --vm           auto (default): each remote job goes to the VM with room (remote.py choose_vm); a VM name pins every job
  --quick        release profile only (a faster, weaker test pass; the land runs both)
  --dry-run      print the plan (changed files -> crates, tests to run, the VM each remote job would use) and exit
  --no-remote    only the local parts (np, python tests)
  --keep         keep this checkout's agent target dirs on the VMs (default: deleted after the run, the biggest disk user)
  --local        PC mode (see above); --remote forces the VM mode when MCR_LOCAL=1 or no VM answers
  --deps         (PC mode) lint and test the dependents of the touched crates too
  --crate NAME   treat the crate as touched (repeatable; to time or re-run a pass without editing)
Logs of the VM jobs: U:/mcwt/reports/preland-<checkout>-{clippy,tests,tests-plain}.log.
"""
import argparse
import os
import re
import subprocess
import sys
import tempfile
import time
import tomllib
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS))
import testpar  # noqa: E402
import verify  # noqa: E402
import worktree  # noqa: E402
import vm_disk  # noqa: E402  (the lease: docs/ref/VM-DISK.md)
import flake_gate as fg  # noqa: E402

ROOT = worktree.ROOT
REPORTS = worktree.WT / "reports"
# a change to one of these affects every crate (Cargo.lock is not here: its graph diff selects, see lock_selection)
WORKSPACE_FILES = ("Cargo.toml", "rust-toolchain", "rust-toolchain.toml")
LOCK_FILE = "Cargo.lock"
WORKSPACE_DIRS = (".cargo/",)
# changed files that are not data a test could read (so they never pull crates in by name)
NOT_DATA_PREFIXES = ("docs/", "oracle/", "tools/", ".claude/", ".github/")
NOT_DATA_SUFFIXES = (".rs", ".md", ".lock", ".toml", ".py", ".java", ".gitignore")
RUST_SUFFIXES = (".rs", ".toml", ".lock")
LOCAL_TARGET = ROOT / "target" / "preland"  # PC mode's persistent target dir (never deleted)
STAMP_DIR = "preland-ok"  # <reports>/preland-ok/<tree hash>.txt


# ---------------------------------------------------------------- pure parts
def git(root, *args):
    p = subprocess.run(["git", *args], cwd=root, capture_output=True, text=True, encoding="utf-8", errors="replace")
    return p.returncode, p.stdout.strip()


def base_ref(root, base):
    """The merge base with `base` (where this checkout forked from), or `base` itself when there is none."""
    rc, mb = git(root, "merge-base", base, "HEAD")
    return mb if rc == 0 and mb else base


def file_at(root, ref, path):
    """The text of `path` at commit `ref`, or None when it is not there."""
    p = subprocess.run(["git", "show", f"{ref}:{path}"], cwd=root, capture_output=True, encoding="utf-8", errors="replace")
    return p.stdout if p.returncode == 0 else None


def changed_files(root, base):
    """Repo-relative paths (slash-separated) changed since the merge base with `base`: commits, uncommitted edits and
    untracked files (minus .gitignore'd ones)."""
    ref = base_ref(root, base)
    _, tracked = git(root, "diff", "--name-only", ref)
    _, untracked = git(root, "ls-files", "-o", "--exclude-standard")
    return sorted({f.strip().replace("\\", "/") for f in (tracked + "\n" + untracked).splitlines() if f.strip()})


def load_workspace(root):
    """{package name: {"dir": "crates/x", "deps": {workspace package names it depends on}}} from crates/*/Cargo.toml."""
    ws = {}
    for toml in sorted(Path(root, "crates").glob("*/Cargo.toml")):
        t = tomllib.loads(toml.read_text(encoding="utf-8"))
        ws[t["package"]["name"]] = {"dir": f"crates/{toml.parent.name}", "deps": set(), "raw": t}
    for name, info in ws.items():
        for kind in ("dependencies", "dev-dependencies", "build-dependencies"):
            for dep, spec in info["raw"].get(kind, {}).items():
                real = spec.get("package", dep) if isinstance(spec, dict) else dep
                if real in ws and real != name:
                    info["deps"].add(real)
        del info["raw"]
    return ws


def crate_of(path, ws):
    for name, info in ws.items():
        if path.startswith(info["dir"] + "/"):
            return name
    return None


def reverse_closure(names, ws):
    """The crates in `names` plus every workspace crate that (transitively) depends on one of them."""
    out = set(names)
    grew = True
    while grew:
        grew = False
        for name, info in ws.items():
            if name not in out and info["deps"] & out:
                out.add(name)
                grew = True
    return out


def parse_lock(text):
    """Cargo.lock text -> {(name, version, source): sorted dependency strings} of its [[package]] entries."""
    return {(p["name"], p["version"], p.get("source", "")): tuple(sorted(p.get("dependencies", [])))
            for p in tomllib.loads(text).get("package", [])}


def name_graph(pkgs):
    """{package name: the names it depends on, over every version} of a parsed lock."""
    g = {}
    for (name, _, _), deps in pkgs.items():
        g.setdefault(name, set()).update(d.split()[0] for d in deps)
    return g


def closure(name, g):
    """`name` and every package it reaches in the name graph `g`."""
    seen, todo = set(), [name]
    while todo:
        n = todo.pop()
        if n not in seen:
            seen.add(n)
            todo.extend(g.get(n, ()))
    return seen


def lock_selection(old_text, new_text, ws):
    """The workspace crates a Cargo.lock change can affect, or None when it cannot be told (a lock missing on either side or
    one that does not parse: the whole workspace). A workspace crate is selected when it is new, or its own dependency list
    changed. An external package that is removed, changes version or changes its dependency list selects every workspace
    crate whose dependency closure reaches it (a shared dep's bump re-tests all its users). A package only added, and used by
    nothing that changed, selects nothing."""
    if old_text is None or new_text is None:
        return None
    try:
        old, new = parse_lock(old_text), parse_lock(new_text)
    except (tomllib.TOMLDecodeError, KeyError, TypeError, ValueError):
        return None
    gone = {k[0] for k in old if k not in new}  # removed, or version-changed
    changed = gone | {k[0] for k in old if k in new and old[k] != new[k]}  # ... or with a changed dependency list
    added = {k[0] for k in new if k not in old}
    g = name_graph(old)
    for n, deps in name_graph(new).items():
        g.setdefault(n, set()).update(deps)
    ws_changed = {n for n in changed if n in ws}
    ext_changed = changed - set(ws)
    return {w for w in ws if w in added or w in ws_changed or closure(w, g) & ext_changed}


def lock_selection_of(root, base, ws):
    """lock_selection of this checkout's Cargo.lock (working copy) against the merge base with `base`."""
    try:
        new = Path(root, LOCK_FILE).read_text(encoding="utf-8", errors="replace")
    except OSError:
        new = None
    return lock_selection(file_at(root, base_ref(root, base), LOCK_FILE), new, ws)


def is_data_file(path):
    return not path.startswith(NOT_DATA_PREFIXES) and not path.endswith(NOT_DATA_SUFFIXES) and "/" in path


def data_readers(files, root, ws):
    """{crate: [changed data files whose base name a source file of that crate mentions]}: a crate whose tests read a
    changed file (include_str!, a path in a test) is touched too, whatever crate the file sits in."""
    data = [f for f in files if is_data_file(f)]
    out = {}
    if not data:
        return out
    for name, info in ws.items():
        texts = [p.read_text(encoding="utf-8", errors="replace") for p in Path(root, info["dir"]).rglob("*.rs")]
        for f in data:
            base = f.rsplit("/", 1)[-1]
            if any(base in t for t in texts):
                out.setdefault(name, []).append(f)
    return out


def python_tests(files, scripts_dir):
    """The tools/scripts/test_*.py to run for the changed files: the test of a changed script (X.py -> test_X.py), a changed
    test itself, a test whose imports include a changed script, or a test whose text names a changed non-Python file."""
    scripts_dir = Path(scripts_dir)
    tests = sorted(p.name for p in scripts_dir.glob("test_*.py"))
    changed = set(files)
    changed_mods = {Path(f).stem for f in files if f.startswith("tools/scripts/") and f.endswith(".py") and "/" not in f[len("tools/scripts/"):]}
    others = [f.rsplit("/", 1)[-1] for f in files if is_data_file(f)]
    picked = set()
    for t in tests:
        stem = t[:-3]
        text = (scripts_dir / t).read_text(encoding="utf-8", errors="replace")
        imports = set(re.findall(r"^\s*(?:import|from)\s+([A-Za-z_]\w*)", text, re.M))
        if f"tools/scripts/{t}" in changed or stem[len("test_"):] in changed_mods or imports & changed_mods \
                or any(len(b) >= 5 and b in text for b in others):
            picked.add(t)
    return sorted(picked)


def plan(files, root, ws, scripts_dir, forced=(), lock_sel=None):
    """What to run for the changed files: {"touched", "test_crates" (sorted, [] = none, None = whole workspace), "rust" (any
    Rust work to check), "readers", "python"}. `lock_sel` is lock_selection's result for a changed Cargo.lock; None (not
    computed, or cannot be told) means the whole workspace."""
    lock = LOCK_FILE in files
    all_ws = any(f in WORKSPACE_FILES or f.startswith(WORKSPACE_DIRS) for f in files) or (lock and lock_sel is None)
    touched = {c for c in (crate_of(f, ws) for f in files) if c}
    if lock and lock_sel is not None:
        touched |= set(lock_sel)
    readers = data_readers(files, root, ws)
    touched |= set(readers) | set(forced)
    rust = all_ws or bool(touched) or any(f.endswith(".rs") for f in files)
    tests = None if all_ws else sorted(reverse_closure(touched, ws))
    return {"touched": sorted(touched), "test_crates": tests, "rust": rust, "all": all_ws, "readers": readers,
            "python": python_tests(files, scripts_dir)}


def test_args(p, profiles, crates=None):
    """The testpar arguments (after `--`) for a plan: the profiles and one -p per crate (none = the workspace). `crates`
    replaces the plan's list (a job of test_jobs)."""
    crates = p["test_crates"] if crates is None else crates
    a = [x for prof in profiles for x in ("--profile", prof)]
    for c in crates or []:
        a += ["-p", c]
    # `cargo test --doc -p <bin-only crate>` is an error ("no library targets"): a plan of bin-only crates (the client alone) has no doctests
    root = Path(__file__).resolve().parents[2]
    if crates and all((root / "crates" / c).is_dir() and not (root / "crates" / c / "src" / "lib.rs").exists() for c in crates):
        a.append("--no-doc")
    return a


def reads_goldens(crate, root):
    """True when the crate's sources mention a golden (oracle/golden paths, mc_golden, a *.golden name): its tests may open the
    VM's golden files, so they run on a VM that holds them. Conservative: a comment counts."""
    return any("golden" in f.read_text(encoding="utf-8", errors="replace") for f in Path(root, "crates", crate).rglob("*.rs"))


def one_pass_vms():
    """True when every `--vm auto` candidate holds the full golden set (remote.GOLDENS_VMS): a job that reads no golden file has
    no VM of its own to go to, so splitting the plan only queues for the heavy slot once more (compute-efficiency.md F4)."""
    import remote
    return all(v in remote.GOLDENS_VMS for v in remote.AUTO_VMS)


def test_jobs(p, root, one_pass=None):
    """The test jobs of a plan: [(needs_goldens, crates)]. The whole workspace is one job that needs the goldens (crates None);
    otherwise ONE job with every crate while all the auto VMs hold the goldens (one slot pass per preland), else the crates that
    read goldens and the rest (which the VM choice may send to the VM without them). `one_pass` forces either (tests)."""
    if p["test_crates"] is None:
        return [(True, None)]
    if one_pass_vms() if one_pass is None else one_pass:
        return [(True, list(p["test_crates"]))] if p["test_crates"] else []
    gold = [c for c in p["test_crates"] if reads_goldens(c, root)]
    plain = [c for c in p["test_crates"] if c not in gold]
    return ([(True, gold)] if gold else []) + ([(False, plain)] if plain else [])


def failed_lines(text, limit=8):
    """The failed tests of a testpar log, for the reasons: the `=== FAILED <profile> <name>` headers when there are any, else
    the `FAIL ...` lines."""
    named = [m.group(1) for m in re.finditer(r"^=== FAILED (\S+ \S+)", text, re.M)]
    out = [ln.strip() for ln in text.splitlines() if re.match(r"\s*(FAIL|\[FAIL\])", ln)]
    return (named or out)[:limit]


def missing_goldens(text):
    """The golden files tests of a log could not read (the PC may lack goldens that only the Oracle VM holds), by file name."""
    names = []
    for m in re.finditer(r"cannot read golden file (.+?) \(", text):
        n = re.split(r"[\\/]", m.group(1))[-1]
        if n not in names:
            names.append(n)
    return names


# ---------------------------------------------------------------- PC mode
def vm_reachable(vms=None):
    """True when one of the VMs (default remote.AUTO_VMS) answers a plain ssh. One short try per VM, so a VM that is off costs
    one connect timeout, not remote.ssh's three retries."""
    import remote
    for vm in (remote.AUTO_VMS if vms is None else vms):
        try:
            if remote.ssh(vm, "true", check=False, retries=1)[0] == 0:
                return True
        except (Exception, SystemExit):
            pass
    return False


def resolve_local(local, remote_flag, vm, env=None, reachable=vm_reachable):
    """(PC mode?, why). Order: --remote; --local; an explicit `--vm NAME` (offload); MCR_LOCAL=1; no VM answering (`reachable()`
    is only called when the others do not decide)."""
    env = os.environ if env is None else env
    if remote_flag:
        return False, "--remote"
    if local:
        return True, "--local"
    if vm != "auto":
        return False, f"--vm {vm}"
    if env.get("MCR_LOCAL") == "1":
        return True, "MCR_LOCAL=1"
    # no VM answering is not a reason to run on the user's PC (user 2026-11-06: "my pc is for gpu tasks only"): the VM mode
    # then fails, and only --local / MCR_LOCAL=1 choose the PC
    return False, ("a VM answers" if reachable() else "no VM answers (VM mode fails; --local runs on this PC)")


def low_priority_kwargs():
    """subprocess.run kwargs that start the child (and, inherited, its children) at below-normal priority."""
    if os.name == "nt":
        return {"creationflags": subprocess.BELOW_NORMAL_PRIORITY_CLASS}
    return {"preexec_fn": lambda: os.nice(10)}


def local_crates(p, deps):
    """The crates PC mode lints and tests: the plan's touched crates, plus their dependents with `deps`; None = the whole
    workspace (a root Cargo.toml / toolchain change)."""
    if p["test_crates"] is None:
        return None
    return list(p["test_crates"]) if deps else list(p["touched"])


def local_clippy_args(crates):
    """The cargo arguments of PC mode's one clippy pass: the shipped feature set (verify.PERF_FEATURES) over `crates` (None = the
    workspace). A `pkg/feature` flag is only passed when pkg is selected: cargo refuses it otherwise."""
    sel = ["--workspace"] if crates is None else [x for c in crates for x in ("-p", c)]
    feats = [x for f in verify.PERF_FEATURES if crates is None or f.split("/")[0] in crates for x in ("--features", f)]
    return ["clippy", *sel, "--all-targets", *feats, "--target-dir", str(LOCAL_TARGET), "--", "-D", "warnings"]


def remote_clippy_args(vm, p, quick, full_clippy=False):
    """The `remote.py clippy` arguments of VM mode. --quick (an agent's check): ONE pass, the shipped feature set (perf layer,
    --all-targets), over the touched crates only (`-p NAME ...`; the whole workspace when a root Cargo.toml / toolchain change
    selects it). Without --quick, or with `full_clippy` (land.py's check): verify.py's two workspace passes."""
    if not quick or full_clippy:
        return ["clippy", "--vm", vm]
    crates = local_crates(p, False)
    return ["clippy", "--vm", vm, "--one-pass", *[x for c in (crates or []) for x in ("-p", c)]]


def local_test_cmd(p, crates, profiles):
    """The testpar command line of PC mode's test pass (the crates of `local_crates`)."""
    return [sys.executable, "-I", str(SCRIPTS / "testpar.py"), "--root", str(ROOT), "--target-dir", str(LOCAL_TARGET), "--nice",
            *test_args(p, profiles, crates)]


def run_low(cmd, log, env=None):
    """Runs cmd at below-normal priority with stdout / stderr in `log`; returns the exit status."""
    with open(log, "w", encoding="utf-8") as fh:
        return subprocess.run(cmd, cwd=ROOT, env=env, stdout=fh, stderr=subprocess.STDOUT, **low_priority_kwargs()).returncode


def run_local(p, crates, profiles, tag):
    """PC mode's clippy pass, then the tests, one after the other (one target dir; cargo would serialise them anyway). Returns
    {"clippy": (ok, detail, log), "tests": (ok, detail, log)}; a step with nothing to do is absent, and the tests are absent
    after a failed clippy."""
    out = {}
    if crates is not None and not crates:
        return out
    env = testpar.cargo_env()
    testpar.heavy_slot(cls=testpar.job_class([], []))  # one of the machine-wide full-run slots (the land lane under MCR_HEAVY_CLASS=0); the testpar child below must not take a second one
    LOCAL_TARGET.mkdir(parents=True, exist_ok=True)
    if p["rust"]:
        log = REPORTS / f"preland-{tag}-local-clippy.log"
        rc = run_low([testpar.cargo_exe(env), *local_clippy_args(crates)], log, env)
        out["clippy"] = (rc == 0, "ok" if rc == 0 else f"exit {rc}", log)
        if rc != 0:
            return out
    log = REPORTS / f"preland-{tag}-local-tests.log"
    rc = run_low(local_test_cmd(p, crates, profiles), log, {**os.environ, "MCR_NO_HEAVY_LOCK": "1"})
    text = read_text(log)
    names = failed_lines(text)
    retried = ""
    # a failure whose tests are all on the known-flaky list is run once more, alone, on this PC (as the VM runs do): passing then is RETRIED
    failed = fg.failed_names(text) if rc != 0 else []
    flaky = fg.load_flaky_file(ROOT) if failed else []
    if failed and all(fg.flaky_reason(flaky, n) for n in failed):
        again_log = REPORTS / f"preland-{tag}-local-rerun.log"
        run_low([*local_test_cmd(p, crates, profiles), *[x for n in sorted(set(failed)) for x in ("-k", n)]], again_log, {**os.environ, "MCR_NO_HEAVY_LOCK": "1"})
        got = {}
        for full, ok in fg.run_results(read_text(again_log)):
            got[full] = got.get(full, True) and ok
        for n in sorted(set(failed)):
            print(f"[preland] RETRIED: {n} failed in the run and passed alone (known flaky: {fg.flaky_reason(flaky, n)})" if got.get(n)
                  else f"[preland] {n} fails alone too (known flaky: {fg.flaky_reason(flaky, n)})", flush=True)
        if all(got.get(n) for n in set(failed)):
            rc, retried = 0, f" ({len(set(failed))} known-flaky test(s) RETRIED and passed alone)"
    detail = ("ok" + retried) if rc == 0 else (f"{len(names)}+ failed: " + "; ".join(names[:3]) if names else f"exit {rc}")
    gold = missing_goldens(text) if rc != 0 else []
    if gold:
        detail += (f" [{len(gold)} golden file(s) are missing on this PC ({', '.join(gold[:3])}{', ...' if len(gold) > 3 else ''}); "
                   "the VMs hold them: rerun with `--vm azure`]")
    out["tests"] = (rc == 0, detail, log)
    return out


# ---------------------------------------------------------------- stamps
def tree_hash(root):
    """The git tree hash of the committed HEAD of `root`, or None when the checkout is dirty (modified, staged or untracked,
    non-ignored files): a run on uncommitted work proves nothing about a tree."""
    rc, st = git(root, "status", "--porcelain")
    if rc != 0 or st.strip():
        return None
    rc, tree = git(root, "rev-parse", "HEAD^{tree}")
    return tree if rc == 0 and re.fullmatch(r"[0-9a-f]{40,64}", tree) else None


def stamp_file(tree, reports=None):
    return Path(REPORTS if reports is None else reports, STAMP_DIR, f"{tree}.txt")


def has_stamp(tree, reports=None):
    return bool(tree) and stamp_file(tree, reports).is_file()


def write_stamp(root, note, reports=None):
    """Writes the preland-ok stamp of the clean committed tree of `root`; returns its path, or None on a dirty tree."""
    tree = tree_hash(root)
    if tree is None:
        return None
    f = stamp_file(tree, reports)
    f.parent.mkdir(parents=True, exist_ok=True)
    head = git(root, "rev-parse", "HEAD")[1]
    f.write_text(f"tree {tree}\ncommit {head}\ncheckout {Path(root).name}\ntime {time.strftime('%Y-%m-%d %H:%M:%S')}\n{note}\n",
                 encoding="utf-8", newline="\n")
    return f


# ---------------------------------------------------------------- the steps
def np_check(root):
    """np_triage's check against the NOT_PORTED table generated from the current sources. (ok, text). A committed table
    that differs only costs a note: the coordinator regenerates it at the land."""
    import np_triage as nt
    root = str(root)
    try:
        kept = nt.load_kept(str(Path(root, *nt.KEPT_LIST.split("/"))))
    except ValueError as e:
        return False, f"np_kept.txt: {e}"
    sites, matched = nt.scan(root, kept)
    nt.add_overrides(root, sites)
    fresh = nt.write_not_ported(sites, root)
    with tempfile.TemporaryDirectory() as td:
        dest = Path(td, *nt.NOT_PORTED_MD.split("/"))
        dest.parent.mkdir(parents=True)
        dest.write_text(fresh, encoding="utf-8", newline="\n")
        problems = nt.check(td, sites, kept, matched)
    if problems:
        return False, "; ".join(problems[:3]) + (f" (+{len(problems) - 3} more)" if len(problems) > 3 else "")
    cur = Path(root, *nt.NOT_PORTED_MD.split("/"))
    stale = not cur.exists() or cur.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n") != fresh
    return True, "ok" + (" (docs/NOT_PORTED.md is stale: the coordinator regenerates it at the land)" if stale else "")


def settings_doc_check():
    """`gen_settings_doc.py --check` (pure Python, well under a second): docs/ref/SETTINGS.md matches the registry. (ok, text)."""
    p = subprocess.run([sys.executable, "-I", str(Path(SCRIPTS, "gen_settings_doc.py")), "--check"], cwd=ROOT, capture_output=True,
                       text=True, encoding="utf-8", errors="replace")
    out = (p.stdout + p.stderr).strip().splitlines()
    if p.returncode == 0:
        return True, "ok"
    return False, (out[-1] if out else f"exit {p.returncode}") + " (run python -I tools/scripts/gen_settings_doc.py and commit the file)"


def run_python_tests(names, scripts_dir):
    """Runs each tools/scripts test locally; [(name, ok, tail)]."""
    out = []
    for n in names:
        p = subprocess.run([sys.executable, "-I", str(Path(scripts_dir, n))], cwd=ROOT, capture_output=True, text=True,
                           encoding="utf-8", errors="replace")
        out.append((n, p.returncode == 0, (p.stdout + p.stderr)[-1500:]))
    return out


def start_remote(args, log):
    """Starts `remote.py <args>` with stdout / stderr in `log`; returns the Popen."""
    fh = open(log, "w", encoding="utf-8")
    return subprocess.Popen([sys.executable, "-I", str(SCRIPTS / "remote.py"), *args], cwd=ROOT, stdout=fh,
                            stderr=subprocess.STDOUT)


def wait_for(log, needle, timeout):
    """True once `needle` shows in the log file (the clippy job has synced and started on the VM)."""
    end = time.time() + timeout
    while time.time() < end:
        try:
            if needle in Path(log).read_text(encoding="utf-8", errors="replace"):
                return True
        except OSError:
            pass
        time.sleep(2)
    return False


def tail(path, n=25):
    try:
        return "\n".join(Path(path).read_text(encoding="utf-8", errors="replace").splitlines()[-n:])
    except OSError:
        return ""


def remote_plan(args):
    """Prints the VM choice of `remote.py <args>` (the --dry-run of the job: nothing starts); returns its exit status."""
    i = args.index("--") if "--" in args else len(args)
    cmd = [sys.executable, "-I", str(SCRIPTS / "remote.py"), *args[:i], "--dry-run", *args[i:]]
    p = subprocess.run(cmd, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace")
    for ln in (p.stdout + p.stderr).splitlines():
        if ln.strip():
            print(f"[preland]   {ln}")
    return p.returncode


def clean_agent_targets(logs, keep, failed=False):
    """Deletes this checkout's agent target dirs on each VM a job ran on (the `[remote] <vm> job` lines of the logs), unless
    `keep` (a FAILED preland passes keep=True, failed=True: the dirs stay so the rerun is incremental). Prints what it
    removed; a VM that fails to answer is only a line."""
    vms = []
    for log in logs:
        for vm in re.findall(r"\[remote\] (\w+) job ", read_text(log)):
            if vm not in vms:
                vms.append(vm)
    if keep:
        why = "preland failed, so" if failed else "--keep:"
        print(f"[preland] {why} this checkout's agent target dirs stay on {', '.join(vms) or 'no VM'}"
              + (" (python -I tools/scripts/remote.py clean-agent --vm <vm> frees them)" if failed else ""))
        return
    for vm in vms:
        p = subprocess.run([sys.executable, "-I", str(SCRIPTS / "remote.py"), "clean-agent", "--vm", vm], cwd=ROOT,
                           capture_output=True, text=True, encoding="utf-8", errors="replace")
        for ln in (p.stdout + p.stderr).splitlines():
            if ln.strip():
                print(f"[preland] {vm}: {ln}" if p.returncode == 0 else f"[preland] {vm}: clean-agent FAILED: {ln}")


def changed_tests(root, base, files, ws, test_crates):
    """(crate, fn name) of the `#[test]` fns new or changed on the branch (flake_gate.changed_names against the merge base), in
    the crates the run tests (test_crates None = every crate)."""
    ref = base_ref(root, base)
    out = set()
    for f in files:
        crate = crate_of(f, ws)
        if not f.endswith(".rs") or not crate or (test_crates is not None and crate not in test_crates) \
                or not Path(root, f).is_file():
            continue
        now = Path(root, f).read_text(encoding="utf-8", errors="replace")
        out.update((crate, n) for n in fg.changed_names(now, file_at(root, ref, f)))
    return sorted(out)


def named_jobs(vm, pkgs, selectors, repeat, profiles):
    """The remote `test` jobs that run the tests matching the testpar `-k` selectors in the packages `pkgs`, `repeat` times each:
    [(needs_goldens, remote.py args)], one per golden split (test_jobs)."""
    out = []
    for gold, crates in test_jobs({"test_crates": sorted(pkgs)}, ROOT):
        a = test_args({"test_crates": crates}, profiles, crates)
        if repeat > 1:
            a += ["--repeat", str(repeat)]
        for s in selectors:
            a += ["-k", s]
        out.append((gold, ["test", "--vm", vm, *([] if gold else ["--no-goldens"]), "--", *a]))
    return out


def rerun_alone(names, profiles, vm, tag, label, logs):
    """Runs each test of `names` (testpar names, `crate/binary::test`) once more, alone, on the VM (blocking remote jobs whose logs
    go into `logs`). {name: passed}: a name with no passing result line is False."""
    got = {}
    for i, (gold, args) in enumerate(named_jobs(vm, sorted({fg.split_full(n)[0] for n in names}), names, 1, profiles)):
        log = REPORTS / f"preland-{tag}-{label}{i}.log"
        logs[f"{label}{i}"] = log
        start_remote(args, log).wait()
        for full, ok in fg.run_results(read_text(log)):
            got[full] = got.get(full, True) and ok
    return {n: got.get(n, False) for n in names}


def read_text(path):
    try:
        return Path(path).read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


def main(argv):
    # log tails can hold any bytes (mojibake player names of the login tests): a cp1252 console must not crash the run
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(errors="replace")
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--vm", default="auto", help="auto (the VM with room per job) or a VM name for every job")
    ap.add_argument("--base", default="main")
    ap.add_argument("--quick", action="store_true")
    ap.add_argument("--full-clippy", action="store_true", help="VM mode with --quick: verify's two workspace clippy passes (land.py's check)")
    ap.add_argument("--profiles", default="checked,release")
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--no-remote", action="store_true")
    ap.add_argument("--keep", action="store_true", help="keep this checkout's agent target dirs on the VMs")
    ap.add_argument("--crate", action="append", default=[])
    ap.add_argument("--local", action="store_true", help="PC mode: everything here, below-normal priority, target/preland")
    ap.add_argument("--remote", action="store_true", help="the VM mode even when MCR_LOCAL=1 or no VM answers (it then fails)")
    ap.add_argument("--deps", action="store_true", help="PC mode: lint and test the dependents of the touched crates too")
    a = ap.parse_args(argv)
    t0 = time.time()
    if not (a.local or a.dry_run or a.no_remote):  # the whole run, the gaps between its VM jobs included: the GC keeps this checkout's dirs
        vm_disk.hold(vm_disk.snapname(ROOT.name), "preland")
    ws = load_workspace(ROOT)
    for c in a.crate:
        if c not in ws:
            raise SystemExit(f"preland: no workspace crate {c!r} (have {', '.join(sorted(ws))})")
    files = changed_files(ROOT, a.base)
    lock_sel = lock_selection_of(ROOT, a.base, ws) if LOCK_FILE in files else None
    p = plan(files, ROOT, ws, SCRIPTS, a.crate, lock_sel)
    profiles = ["release"] if a.quick else [x for x in a.profiles.split(",") if x]
    try:
        flaky = fg.load_flaky_file(ROOT)
    except ValueError as e:
        raise SystemExit(f"preland: {fg.FLAKY_FILE} {e}")
    print(f"[preland] {len(files)} changed file(s) since {a.base}; touched crates: {', '.join(p['touched']) or 'none'}")
    if LOCK_FILE in files:
        print("[preland] Cargo.lock: " + ("cannot be compared with the base: the whole workspace" if lock_sel is None else
                                          f"its dependency graph change selects {', '.join(sorted(lock_sel)) or 'no crate'}"))
    for c, fs in sorted(p["readers"].items()):
        print(f"[preland]   {c} reads changed {', '.join(fs)}")
    print(f"[preland] tests: {'the whole workspace' if p['test_crates'] is None else (', '.join(p['test_crates']) or 'none')}"
          f" ({'+'.join(profiles)}); python: {', '.join(p['python']) or 'none'}; clippy: {'yes' if p['rust'] else 'no (no Rust change)'}")
    local, why = resolve_local(a.local, a.remote, a.vm) if not a.no_remote else (False, "--no-remote")
    lcrates = local_crates(p, a.deps)
    if local:
        print(f"[preland] PC mode ({why}): one clippy pass (the shipped feature set) and the tests of "
              f"{'the whole workspace' if lcrates is None else (', '.join(lcrates) or 'no crate')}"
              f"{' (touched + dependents)' if a.deps else ' (touched only; --deps adds the dependents)'}, target {LOCAL_TARGET}")
    jobs = test_jobs(p, ROOT)
    for gold, crates in ([] if local else jobs):
        print(f"[preland]   test job: {'the whole workspace' if crates is None else ', '.join(crates)} "
              f"({'needs the goldens' if gold else 'no golden file: --no-goldens'})")
    gate = changed_tests(ROOT, a.base, files, ws, p["test_crates"]) if p["rust"] and not a.no_remote else []
    gate_jobs = []
    if gate:
        gate_names = ", ".join(f"{c}/{n}" for c, n in gate)
        print(f"[preland] flake gate: {len(gate)} new or changed test(s), {fg.FLAKE_REPEAT} runs each on the VM"
              f"{' (PC mode: skipped)' if local else ''}: {gate_names}")
        if not local:
            gate_jobs = named_jobs(a.vm, sorted({c for c, _ in gate}), sorted({"::" + n for _, n in gate}),
                                   fg.FLAKE_REPEAT, profiles)
    if a.dry_run:
        if local:
            if p["rust"] and (lcrates is None or lcrates):
                print("[preland] clippy: cargo " + " ".join(local_clippy_args(lcrates)))
                print("[preland] tests: " + " ".join(local_test_cmd(p, lcrates, profiles)))
        elif p["rust"] and not a.no_remote:
            print(f"[preland] clippy on --vm {a.vm}:")
            remote_plan(remote_clippy_args(a.vm, p, a.quick, a.full_clippy))
            for gold, crates in jobs:
                print(f"[preland] tests on --vm {a.vm} ({'goldens' if gold else '--no-goldens'}):")
                remote_plan(["test", "--vm", a.vm, *([] if gold else ["--no-goldens"]), "--", *test_args(p, profiles, crates)])
        return 0
    REPORTS.mkdir(parents=True, exist_ok=True)
    tag = re.sub(r"[^A-Za-z0-9_.-]", "_", ROOT.name)[-40:]
    clippy_log = REPORTS / f"preland-{tag}-clippy.log"
    procs, logs = {}, {}  # job key -> Popen / log path
    if p["rust"] and not a.no_remote and not local:
        procs["clippy"], logs["clippy"] = start_remote(remote_clippy_args(a.vm, p, a.quick, a.full_clippy), clippy_log), clippy_log
        # each test job starts once the previous job has synced: two syncs of one checkout at once would race on the bundle
        wait_for(clippy_log, " job ", 180)
        for gold, crates in jobs:
            key = "tests" if gold else "tests-plain"
            log = REPORTS / f"preland-{tag}-{key}.log"
            procs[key], logs[key] = start_remote(["test", "--vm", a.vm, *([] if gold else ["--no-goldens"]), "--",
                                                  *test_args(p, profiles, crates)], log), log
            wait_for(log, " job ", 180)
        for gold, gargs in gate_jobs:  # the flake gate runs beside the test jobs
            key = "flake" if gold else "flake-plain"
            log = REPORTS / f"preland-{tag}-{key}.log"
            procs[key], logs[key] = start_remote(gargs, log), log
            wait_for(log, " job ", 180)
    results = {}  # step -> (ok, detail)
    if local:
        for k, (ok, detail, log) in run_local(p, lcrates, profiles, tag).items():
            results[k] = (ok, detail)
            print(f"[preland] {k}: {detail} ({log})", flush=True)
            if not ok:
                print(tail(log, 40), flush=True)
    results["np"] = np_check(ROOT)
    print(f"[preland] np-triage: {results['np'][1]}", flush=True)
    results["settings-doc"] = settings_doc_check()
    print(f"[preland] settings-doc: {results['settings-doc'][1]}", flush=True)
    py = run_python_tests(p["python"], SCRIPTS)
    results["python"] = (all(ok for _, ok, _ in py), f"{sum(ok for _, ok, _ in py)}/{len(py)} ok")
    for n, ok, out in py:
        print(f"[preland] python {n}: {'ok' if ok else 'FAILED'}")
        if not ok:
            print(out)
    test_results = []  # (ok, failed test names, exit status) of each test job
    main_failed, gate_keys, gate_rcs = [], [], []  # the failed tests of the test jobs; the flake gate's jobs and exit statuses
    for name, pr in procs.items():
        rc = pr.wait()
        text = read_text(logs[name])
        if name == "clippy":
            ok = rc == 0
            passes = re.findall(r"\[clippy\] (.+?) FAILED", text)
            results["clippy"] = (ok, "ok" if ok else ("failed: " + ", ".join(passes) if passes else f"exit {rc}"))
            print(f"[preland] clippy: {results['clippy'][1]} ({logs[name]})", flush=True)
            if not ok:
                print(tail(logs[name], 40))
        elif name.startswith("flake"):
            gate_keys.append(name)
            gate_rcs.append(rc)
            print(f"[preland] {name}: exit {rc} ({logs[name]})", flush=True)
        else:
            names = failed_lines(text)
            main_failed += fg.failed_names(text) if rc != 0 else []
            test_results.append((rc == 0, names, rc))
            print(f"[preland] {name}: {'ok' if rc == 0 else 'failed'} ({logs[name]})", flush=True)
            if rc != 0:
                print(tail(logs[name], 40))
    # a failure whose tests are all on the known-flaky list is re-run once, alone; passing then is RETRIED, not a failure
    if test_results and not all(r[0] for r in test_results) and main_failed:
        names = sorted(set(main_failed))
        if all(fg.flaky_reason(flaky, n) for n in names):
            again = rerun_alone(names, profiles, a.vm, tag, "rerun-run", logs)
            for n in names:
                why = fg.flaky_reason(flaky, n)
                print(f"[preland] RETRIED: {n} failed in the run and passed alone (known flaky: {why})" if again.get(n)
                      else f"[preland] {n} fails alone too (known flaky: {why})", flush=True)
            if all(again.get(n) for n in names):
                test_results = [(True, [], 0)]
    if test_results:
        ok = all(r[0] for r in test_results)
        names = [n for _, ns, _ in test_results for n in ns]
        bad_rc = next((rc for r_ok, _, rc in test_results if not r_ok), 0)
        results["tests"] = (ok, "ok" if ok else (f"{len(names)}+ failed: " + "; ".join(names[:3]) if names else f"exit {bad_rc}"))
    if gate_keys:
        counts = fg.gate_counts([r for k in gate_keys for r in fg.run_results(read_text(logs[k]))], gate)
        bad, short, not_run = fg.gate_problems(counts, gate)
        known = [n for n in bad if fg.flaky_reason(flaky, n)]
        alone = rerun_alone(known, profiles, a.vm, tag, "rerun-gate", logs) if known else {}
        problems = []
        for n, (passed, runs) in sorted(bad.items()):
            why = fg.flaky_reason(flaky, n)
            if why and alone.get(n):
                print(f"[preland] RETRIED: {n} passed {passed}/{runs} in the flake gate and passed alone (known flaky: {why})",
                      flush=True)
                continue
            line = f"FLAKY: {n} passed {passed}/{runs}" + (f" (known flaky: {why}; it fails alone too)" if why else "")
            problems.append(line)
            print(f"[preland] {line}", flush=True)
        for n, (passed, runs) in sorted(short.items()):
            problems.append(f"flake gate: {n} ran {runs}/{fg.FLAKE_REPEAT} times")
        for crate, fn in not_run:
            print(f"[preland] flake gate: {crate}/{fn} did not run (no binary of it in this profile?)", flush=True)
        if not counts and any(gate_rcs):
            problems.append(f"flake gate job exit {next(rc for rc in gate_rcs if rc)}")
        results["flake"] = (not problems, "; ".join(problems) if problems else f"ok ({len(counts)} run(s) x{fg.FLAKE_REPEAT})")
    bad = [f"{k} {v[1]}" for k, v in results.items() if not v[0]]
    if logs:  # a failed preland keeps its target dirs: the rerun after the fix is incremental (`remote.py clean-agent` frees them)
        clean_agent_targets(list(logs.values()), a.keep or bool(bad), failed=bool(bad) and not a.keep)
    elapsed = time.time() - t0
    if bad:
        print(f"PRELAND FAILED: {'; '.join(bad)} ({elapsed:.0f}s)")
        return 1
    done = ", ".join(f"{k} {v[1].split(' (')[0]}" for k, v in results.items())
    if not a.no_remote:  # a --no-remote run skipped the Rust jobs: it proves nothing about the tree
        note = "".join(x + chr(10) for x in (f"mode {'local' if local else 'vm'}", f"profiles {'+'.join(profiles)}",
                                          f"deps {'yes' if (a.deps or not local) else 'no'}",
                                          f"crates {'workspace' if p['test_crates'] is None else ','.join(p['test_crates']) or 'none'}",
                                          f"results {done}"))
        stamp = write_stamp(ROOT, note)
        print(f"[preland] stamp: {stamp}" if stamp else "[preland] no stamp: the checkout has uncommitted changes")
    print(f"PRELAND OK ({'local, ' if local else ''}{done}) in {elapsed:.0f}s")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
