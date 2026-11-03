#!/usr/bin/env python3
"""
nightly.py - the unattended nightly full gate, run ON the Azure VM (QUEUE HZW-5). Cron starts it at 09:00 UTC
(nightly_install.py installs the copy at ~/mcwt/nightly/nightly.py); it never runs on the PC.

  python3 -I ~/mcwt/nightly/nightly.py                 the night: main -> verify -> compare -> bisect -> report
  python3 -I ~/mcwt/nightly/nightly.py --dry-run       the plan only: the commit, its age, the free disk (no build, no report)
  python3 -I ~/mcwt/nightly/nightly.py --latest        print the newest report (remote.py nightly reads it this way)
  python3 -I ~/mcwt/nightly/nightly.py --date D        the night for date D (YYYY-MM-DD; a rerun overwrites that night)

The night:
  1. main: the VM has no GitHub access (the repo is private, no credentials), so "origin/main" is the main the PC last
     synced to the VM: refs/pc/branch-main (`remote.py sync main --vm azure` on the PC). The report says how old it is.
  2. disk: under MIN_FREE_GB free on the VM -> the night is SKIPPED and logged (nothing is built).
  3. verify: verify.py HEAD --perf-layer --export --release-only on a snapshot of that commit (the land's --full verify;
     no screenshot pass, that needs the PC GPU). Its own work dir: ~/mcwt/nightly-wt (the land's target dirs are not touched).
  4. compare with the previous real night (OK / FAILED): new failures, newly passing, still failing, duration changes.
  5. on new failures: the HZW-2 auto-bisect (land.auto_bisect_note, imported from the snapshot) over the commits since the
     last green night, each probe rerunning only the new failures. The culprit goes into the report.
  6. reports: ~/mcwt/reports/nightly/<date>.json, <date>.txt, <date>.verify.log; a green night writes last-green-full.txt
     there. Then every target dir of the nightly is deleted (the VM disk is small; the snapshots stay, they are small).

Exit: 0 when the night ran (OK, FAILED or SKIPPED: the report says which), 3 when another night holds the lock.
"""
import argparse
import datetime
import importlib
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

try:
    import fcntl  # the VM is Linux; the tests of the pure functions run on Windows too
except ImportError:  # pragma: no cover
    fcntl = None

HOME = Path.home()
REPO = Path(os.environ.get("MCR_REPO", str(HOME / "mc-rs")))  # the VM's clone (cloned from the PC's bundles, no origin)
WT = Path(os.environ.get("MCR_NIGHTLY_WT", str(HOME / "mcwt" / "nightly-wt")))  # the nightly's own work dir
REPORTS = Path(os.environ.get("MCR_NIGHTLY_REPORTS", str(HOME / "mcwt" / "reports" / "nightly")))
MAIN_REF = "refs/pc/branch-main"  # the PC's main, as remote.py sync left it on the VM
MIN_FREE_GB = 100  # below this free space on the VM the night is skipped (the verify's target dirs need ~60 GB)
STALE_MAIN_H = 36  # a main older than this (its commit time) gets a warning in the report
LAST_GREEN = "last-green-full.txt"  # land.py's name for it: land.auto_bisect_note reads it from the report dir
LINKS = ("oracle/golden", "vendor-private", "reference", "tools/rust", "tools/jdk", "tools/bin")  # gitignored inputs
SNAP_KEEP = ("target", "oracle/golden", "oracle/golden-overlay", "vendor-private", "reference", "tools/rust", "tools/jdk",
             "tools/bin", "oracle/build")  # what `git clean` leaves alone in a reused snapshot (remote.py SNAP_PREP's list)
STEP_NAMES = {"np-triage check": "np-triage", "clippy perf-layer": "clippy-perf", "clippy": "clippy", "export": "export"}
DUR_FACTOR, DUR_MIN_S, DUR_TOP = 1.5, 10.0, 10  # a duration change: x1.5 and 10 s or more; the 10 biggest are listed
VERIFY_RE = re.compile(r"^VERIFY (OK|FAILED) (\S+) in (\d+)s\s*$", re.M)
STEP_RE = re.compile(r"^\[verify\] (np-triage check|clippy perf-layer|clippy|export) (clean|FAILED)", re.M)
NIGHT_RE = re.compile(r"^\d{4}-\d{2}-\d{2}\.json$")
TARGET_DIRS = ("target-verify", "target-verify-perf", "target-clippy", "target-clippy-perf")  # the verify.py names (in WT)
PERF_SUFFIX = "+perf-layer"
STEP = "step"  # the label of a failed verify step in the bisect's item list (its name: np-triage, clippy, ...)


# ---------------------------------------------------------------- pure parts (tested by test_nightly.py)
def utc_now():
    return datetime.datetime.now(datetime.timezone.utc)


def iso(dt):
    return dt.astimezone(datetime.timezone.utc).isoformat(timespec="seconds")


def skip_reason(free_gb, min_gb=MIN_FREE_GB):
    """None when the night may run; else the reason it is skipped (free space under the minimum)."""
    if free_gb < min_gb:
        return f"only {free_gb:.1f} GB free on the VM (the night needs {min_gb} GB)"
    return None


def parse_verify_line(text):
    """(ok, short revision, seconds) of the last `VERIFY OK|FAILED <rev> in <s>s` line, or None when there is none."""
    found = VERIFY_RE.findall(text)
    if not found:
        return None
    status, short, secs = found[-1]
    return status == "OK", short, int(secs)


def parse_steps(text):
    """{step: "ok" | "FAILED"} for the verify steps that ran (np-triage, clippy, clippy-perf, export)."""
    return {STEP_NAMES[name]: ("FAILED" if state == "FAILED" else "ok") for name, state in STEP_RE.findall(text)}


def split_label(label, perf_features=()):
    """A test label ("release" or "release+perf-layer") -> (profile, cargo feature list)."""
    prof, _, extra = label.partition("+")
    return prof, (list(perf_features) if extra == "perf-layer" else [])


def collect_tests(base, perf):
    """The tests of a night: {"<label> | <test name>": {label, name, ok, secs}} from the two verify reports (testpar's JSON;
    base = the default-feature pass, perf = the perf-layer pass, None when it did not run)."""
    out = {}
    for rep, suffix in ((base, ""), (perf, PERF_SUFFIX)):
        if not rep:
            continue
        for r in rep.get("results", []):
            label = r["profile"] + suffix
            out[f"{label} | {r['name']}"] = {"label": label, "name": r["name"], "ok": bool(r["ok"]),
                                             "secs": round(float(r["secs"]), 2)}
    return out


def failures_of(tests):
    return sorted(k for k, t in tests.items() if not t["ok"])


def compare(prev, cur, dur_factor=DUR_FACTOR, dur_min_s=DUR_MIN_S, top=DUR_TOP):
    """What changed since the previous real night (prev None: the first one). Keys are the tests' "<label> | <name>"."""
    pt = (prev or {}).get("tests", {})
    ct = cur.get("tests", {})
    new_fail, new_pass, still, durs = [], [], 0, []
    for k in sorted(ct):
        c, p = ct[k], pt.get(k)
        if not c["ok"]:
            if p is None or p["ok"]:
                new_fail.append(k)
            else:
                still += 1
        elif p is not None and not p["ok"]:
            new_pass.append(k)
        if p is not None and c["ok"] and p["ok"] and p["secs"] > 0 and c["secs"] > 0:
            lo, hi = sorted((p["secs"], c["secs"]))
            if hi >= lo * dur_factor and hi - lo >= dur_min_s:
                durs.append({"test": k, "prev_s": p["secs"], "cur_s": c["secs"]})
    durs.sort(key=lambda d: -abs(d["cur_s"] - d["prev_s"]))
    ps, cs = (prev or {}).get("steps", {}), cur.get("steps", {})
    return {
        "prev_date": (prev or {}).get("date"),
        "prev_verdict": (prev or {}).get("verdict"),
        "new_failures": new_fail,
        "new_passes": new_pass,
        "still_failing": still,
        "new_step_failures": sorted(s for s, v in cs.items() if v == "FAILED" and ps.get(s) != "FAILED"),
        "duration_changes": durs[:top],
        "duration_changes_total": len(durs),
        "added": len([k for k in ct if k not in pt]),
        "removed": len([k for k in pt if k not in ct]),
    }


def new_items(cmp):
    """The bisect's items for the new failures: (label, name) pairs; a failed verify step is (STEP, step name)."""
    return [tuple(k.split(" | ", 1)) for k in cmp["new_failures"]] + [(STEP, s) for s in cmp["new_step_failures"]]


def latest_night(report_dir, before=None):
    """The newest night record (dict) with a real verdict (OK / FAILED) dated before `before` (ISO date, or None = any)."""
    if not Path(report_dir).is_dir():
        return None
    for p in sorted(Path(report_dir).iterdir(), reverse=True):
        if not NIGHT_RE.match(p.name) or (before and p.name[:-5] >= before):
            continue
        try:
            rec = json.loads(p.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            continue
        if rec.get("verdict") in ("OK", "FAILED"):
            return rec
    return None


def render_text(rec):
    """The short text report of a night (the coordinator reads this one)."""
    cmp = rec.get("compare") or {}
    head = f"NIGHTLY {rec['date']}: {rec['verdict']}"
    if rec.get("commit"):
        head += f"  commit {rec['commit'][:8]} \"{rec.get('subject', '')}\" (main on the VM: {rec.get('commit_time', '?')}, " \
                f"{rec.get('main_age_h', '?')} h old)"
    lines = [head]
    if rec["verdict"] == "SKIPPED":
        lines.append(f"  skipped: {rec.get('reason', '?')}")
    if rec.get("verify_line"):
        lines.append(f"  verify: {rec['verify_line']}")
    if rec.get("steps"):
        lines.append("  steps: " + ", ".join(f"{k} {v}" for k, v in sorted(rec["steps"].items())))
    tests = rec.get("tests") or {}
    if tests:
        ok = sum(1 for t in tests.values() if t["ok"])
        lines.append(f"  tests: {ok} ok, {len(tests) - ok} failed of {len(tests)}")
    if cmp.get("prev_date"):
        lines.append(f"  vs {cmp['prev_date']} ({cmp.get('prev_verdict')}): {len(cmp['new_failures'])} new failure(s), "
                     f"{len(cmp['new_passes'])} newly passing, {cmp['still_failing']} still failing, "
                     f"{cmp['added']} added, {cmp['removed']} removed, {cmp['duration_changes_total']} duration change(s)")
    else:
        lines.append("  vs previous night: none to compare with")
    if cmp.get("new_failures") or cmp.get("new_step_failures"):
        lines.append("  NEW FAILURES:")
        lines += [f"    - {k}" for k in cmp.get("new_failures", [])]
        lines += [f"    - verify step {s}" for s in cmp.get("new_step_failures", [])]
    if rec.get("culprit"):
        lines.append(f"  CULPRIT: {rec['culprit']}")
    if cmp.get("new_passes"):
        lines.append("  NEWLY PASSING:")
        lines += [f"    - {k}" for k in cmp["new_passes"]]
    if cmp.get("duration_changes"):
        lines.append("  DURATION CHANGES (biggest first):")
        lines += [f"    - {d['test']}: {d['prev_s']:.0f} s -> {d['cur_s']:.0f} s" for d in cmp["duration_changes"]]
    if rec.get("failures") and rec["verdict"] == "FAILED":
        lines.append(f"  failing now: {len(rec['failures'])} (all: {', '.join(rec['failures'][:20])}"
                     f"{' ...' if len(rec['failures']) > 20 else ''})")
    for w in rec.get("warnings", []):
        lines.append(f"  warning: {w}")
    lines.append(f"  disk: {rec.get('free_gb_start', '?')} GB free at start, {rec.get('free_gb_end', '?')} GB after the target dirs")
    return "\n".join(lines) + "\n"


# ---------------------------------------------------------------- git and the snapshot
def git(cwd, *args):
    p = subprocess.run(["git", *args], cwd=str(cwd), capture_output=True, text=True, encoding="utf-8", errors="replace")
    return p.returncode, p.stdout + p.stderr


def resolve_main():
    """(sha, subject, commit time ISO) of the VM's main, or None when there is none."""
    rc, out = git(REPO, "rev-parse", "--verify", "-q", MAIN_REF)
    if rc != 0:
        return None
    sha = out.strip()
    _, meta = git(REPO, "log", "-1", "--format=%ct%x09%s", sha)
    ct, _, subj = meta.strip().partition("\t")
    return sha, subj, iso(datetime.datetime.fromtimestamp(int(ct), datetime.timezone.utc))


def checkout_snapshot(name, sha):
    """The work dir WT/<name> at `sha` (detached; created on first use, reset after), with the gitignored inputs linked
    from the VM clone (what remote.py's SNAP_PREP links). Returns its path."""
    d = WT / name
    WT.mkdir(parents=True, exist_ok=True)
    if (d / ".git").exists():
        git(d, "checkout", "-q", "--detach", "-f", sha)
        git(d, "clean", "-fdq", *[x for l in SNAP_KEEP for x in ("-e", l)])
    else:
        if d.exists():
            shutil.rmtree(d)
        git(REPO, "worktree", "prune")
        rc, out = git(REPO, "worktree", "add", "--detach", str(d), sha)
        if rc != 0:
            raise RuntimeError(f"git worktree add {d} {sha[:8]} failed: {out[-400:]}")
    for l in LINKS:
        p = d / l
        if not p.exists() and not p.is_symlink() and (REPO / l).exists():
            p.parent.mkdir(parents=True, exist_ok=True)
            p.symlink_to(REPO / l, target_is_directory=True)
    return d


def read_json(path):
    try:
        return json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def free_gb(path):
    return shutil.disk_usage(str(path)).free / 2**30


def drop_targets():
    """Deletes the nightly's target dirs (verify's and the bisect probes'); the snapshots stay."""
    for p in sorted(WT.glob("target*")):
        if p.is_dir() and not p.is_symlink():
            shutil.rmtree(p, ignore_errors=True)


# ---------------------------------------------------------------- verify and the bisect
def run_verify(snap, env):
    p = subprocess.run([sys.executable, "-I", str(snap / "tools" / "scripts" / "verify.py"), "HEAD", "--perf-layer", "--export",
                        "--release-only"], cwd=str(snap), env=env, capture_output=True, text=True, encoding="utf-8",
                       errors="replace")
    return p.returncode, p.stdout + p.stderr


def load_tests(short):
    base = read_json(WT / "reports" / f"verify-{short}.json")
    perf = read_json(WT / "reports" / f"verify-perf-{short}.json")
    return collect_tests(base, perf)


def import_from(snap, name):
    """Imports a tools/scripts module of the snapshot (land, verify): the tested commit's own code."""
    scripts = str(snap / "tools" / "scripts")
    if scripts not in sys.path:
        sys.path.insert(0, scripts)
    return importlib.import_module(name)


def probe_fails(sha, items, perf_features):
    """True when any of `items` ((label, name) pairs) still fails when the probe commit `sha` is built and run alone."""
    verify = import_from(WT / "nightly-snap", "verify")
    testpar = import_from(WT / "nightly-snap", "testpar")
    d = checkout_snapshot("nightly-bisect", sha)
    env = testpar.cargo_env()
    cargo = testpar.cargo_exe(env)
    for label, name in items:
        if label == STEP:
            target = WT / "target-nightly-bisect"
            if name == "np-triage":
                fails = not verify.np_check(d)
            elif name in ("clippy", "clippy-perf"):
                cargs, tdir = (verify.CLIPPY_PASSES[0][1], "target-nightly-bisect-clippy") if name == "clippy" else \
                    (verify.CLIPPY_PASSES[1][1], "target-nightly-bisect-clippy-perf")
                fails = not verify.run_clippy(d, list(cargs), WT / tdir, name)
            else:  # export
                fails = not verify.export_check(d, target)
            if fails:
                return True
            continue
        prof, feats = split_label(label, perf_features)
        target = WT / ("target-nightly-bisect-perf" if feats else "target-nightly-bisect")
        if name.startswith("doctests"):
            cmd = [cargo, "test", "--profile", prof, "--doc", "--workspace", "--target-dir", str(target)]
            if feats:
                cmd += ["--features", ",".join(feats)]
        else:
            cmd = [sys.executable, "-I", str(d / "tools" / "scripts" / "testpar.py"), "--root", str(d), "--target-dir",
                   str(target), "--profile", prof, "--no-doc", "-k", name]
            for f in feats:
                cmd += ["--features", f]
        p = subprocess.run(cmd, cwd=str(d), env=env, capture_output=True, text=True, encoding="utf-8", errors="replace")
        print(f"[nightly] bisect probe {sha[:8]} {label} {name[:80]}: {'FAILS' if p.returncode else 'passes'}", flush=True)
        if p.returncode != 0:
            return True
    return False


class BisectCtx:
    """What land.auto_bisect_note reads from land's Ctx: the report dir, the failed items, git on the tested snapshot, say,
    and the hook that reruns the items on a probe commit."""

    def __init__(self, snap, items, rerun):
        self.snap, self.report_dir = Path(snap), REPORTS
        self.failed_tests, self.failed_scenes = list(items), []
        self.hooks = {"bisect-run": rerun}
        self.args = None

    def git(self, *args, check=None):
        return git(self.snap, *args)

    def say(self, text=""):
        print(text, flush=True)


def bisect(snap, items):
    """The HZW-2 auto-bisect of the night's new failures (land.auto_bisect_note, from the tested snapshot). Never raises."""
    try:
        land = import_from(snap, "land")
        verify = import_from(snap, "verify")
        ctx = BisectCtx(snap, items, lambda c, sha, tests, scenes: probe_fails(sha, tests, verify.PERF_FEATURES))
        return land.auto_bisect_note(ctx).strip().strip("()")
    except (Exception, SystemExit) as e:
        return f"auto-bisect failed: {e}"


# ---------------------------------------------------------------- the night
def night(date, dry=False):
    REPORTS.mkdir(parents=True, exist_ok=True)
    now = utc_now()
    rec = {"date": date, "started": iso(now), "verdict": None, "source": MAIN_REF, "warnings": [],
           "free_gb_start": round(free_gb(HOME), 1)}
    main = resolve_main() if REPO.is_dir() else None
    reason = skip_reason(rec["free_gb_start"])
    if not reason and not main:
        reason = f"no {MAIN_REF} on the VM (run remote.py sync main --vm azure on the PC)"
    if reason:
        rec.update(verdict="SKIPPED", reason=reason)
    else:
        sha, subj, ctime = main
        age = (now - datetime.datetime.fromisoformat(ctime)).total_seconds() / 3600
        rec.update(commit=sha, subject=subj, commit_time=ctime, main_age_h=round(age, 1))
        if age > STALE_MAIN_H:
            rec["warnings"].append(f"main on the VM is {age:.0f} h old: sync it from the PC (remote.py sync main --vm azure)")
    if dry:
        print(json.dumps({k: rec.get(k) for k in ("date", "verdict", "reason", "commit", "subject", "main_age_h",
                                                  "free_gb_start", "warnings")}, indent=1))
        if not reason:
            print(f"[nightly] dry run: would verify {rec['commit'][:8]} (WT {WT}, reports {REPORTS})")
        return rec
    try:
        if not reason:
            run_night_build(rec)
    finally:
        rec["finished"] = iso(utc_now())
        drop_targets()
        rec["free_gb_end"] = round(free_gb(HOME), 1)
        write_night(rec)
    return rec


def run_night_build(rec):
    os.environ["MCR_WT"] = str(WT)  # verify.py / land.py / testpar.py read the work dir from it
    snap = checkout_snapshot("nightly-snap", rec["commit"])
    rc, out = run_verify(snap, dict(os.environ, MCR_WT=str(WT)))
    (REPORTS / f"{rec['date']}.verify.log").write_text(out, encoding="utf-8")
    line = parse_verify_line(out)
    rec["verify_rc"] = rc
    if line:
        ok, short, secs = line
        rec.update(verify_line=f"VERIFY {'OK' if ok else 'FAILED'} {short} in {secs}s", verify_secs=secs)
        rec["tests"] = load_tests(short)
    else:
        ok = False
        rec.update(verify_line=f"no VERIFY line (rc {rc})", verify_secs=None, tests={})
    rec["steps"] = parse_steps(out)
    rec["verdict"] = "OK" if ok else "FAILED"
    rec["failures"] = failures_of(rec["tests"])
    prev = latest_night(REPORTS, before=rec["date"])
    cmp = compare(prev, rec)
    rec["compare"] = cmp
    items = new_items(cmp)
    if ok:
        (REPORTS / LAST_GREEN).write_text(rec["commit"] + "\n", encoding="utf-8")
    elif items:
        print(f"[nightly] {len(items)} new failure(s): bisecting since the last green night", flush=True)
        rec["culprit"] = bisect(snap, items)
    else:
        rec["culprit"] = "" if cmp["new_failures"] or cmp["new_step_failures"] else "no new failure (the same as the previous night)"


def write_night(rec):
    REPORTS.mkdir(parents=True, exist_ok=True)
    (REPORTS / f"{rec['date']}.json").write_text(json.dumps(rec, indent=1, sort_keys=True), encoding="utf-8")
    (REPORTS / f"{rec['date']}.txt").write_text(render_text(rec), encoding="utf-8")
    print(render_text(rec), flush=True)


def latest_text():
    days = sorted(p for p in REPORTS.glob("*.txt") if re.match(r"\d{4}-\d{2}-\d{2}\.txt$", p.name)) if REPORTS.is_dir() else []
    if not days:
        return "no nightly report yet (" + str(REPORTS) + ")\n"
    return days[-1].read_text(encoding="utf-8")


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--latest", action="store_true", help="print the newest report and exit")
    ap.add_argument("--date", help="the night's date, YYYY-MM-DD (default: today UTC)")
    a = ap.parse_args(argv)
    if a.latest:
        sys.stdout.write(latest_text())
        return 0
    date = a.date or utc_now().date().isoformat()
    if a.dry_run:
        night(date, dry=True)
        return 0
    REPORTS.mkdir(parents=True, exist_ok=True)
    lock = open(REPORTS / "nightly.lock", "w")
    if fcntl is not None:
        try:
            fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError:
            print("[nightly] another night is running (its lock is held)", flush=True)
            return 3
    night(date)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
