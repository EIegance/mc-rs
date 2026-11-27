#!/usr/bin/env python3
"""
remote.py - run the heavy headless jobs (verify, testpar, oracle captures, mutation runs) on a Linux VM over ssh, so
the PC stays free (docs/CLOUD.md, D218). The repo lives at ~/mc-rs on each VM (cloned from a git bundle; no GitHub
there); Mojang files (jars, goldens) are fetched / captured ON the VM and never copied off it.

  --summary (anywhere before `--`; env MCR_SUMMARY=1 sets it): a job's full log goes to reports/<job>.log and only failures
                                                    (failed tests with their panic, errors, `test result:` lines, the final
                                                    OK / FAILED line) are printed, plus the log path - for agents
  remote.py sync [REV] [--vm azure|oracle|aws|gcp]            bundle new commits -> VM, fetch them (refs/pc/*)
  remote.py verify [REV] [--vm azure] [--no-clippy] [--perf-layer] [--export]
                                                    sync + verify.py on a VM snapshot (the flags are verify.py's:
                                                    the performance layer pass, the vanilla-export check); fetches
                                                    the report back; prints "VERIFY OK <rev>" / "VERIFY FAILED <rev>" last
  remote.py test [--vm auto] [--no-goldens] [--dry-run] -- <testpar args>
                                                    sync + testpar.py for the current work (uncommitted tracked and
                                                    new files included, via a temporary commit) in a per-checkout snapshot
  remote.py perf [--vm oracle] [--rev A [--rev B]] [--rounds N] [--phases P...|--scene survey-busy] [--no-profile]
                                                    the server perf probe on Linux (perfbench.py, SPB): perf_probe built
                                                    at A (before) and B (after), N interleaved A B rounds of crowd + busy,
                                                    one perf record per side (tick-thread hotspots); no --rev = the current
                                                    work alone. Prints the medians table; the JSON comes back to reports/
  remote.py sccache [--vm azure] [--zero]               the VM's shared compile cache (sccache): hits, misses, size. test / clippy take
                                                    --no-sccache (cold timing; MCR_NO_SCCACHE=1 for the job)
  remote.py clippy [--vm auto] [--one-pass [-p CRATE ...]] [--dry-run]          verify's two clippy passes (default + perf layer) on the current
                                                    work, own target dirs; for agents (never run `verify` from a worktree)
  remote.py capture SUITE... [--vm azure] [-j N]      sync + oracle.py on the VM. Run from the main checkout the goldens land in
                                                    ~/mc-rs/oracle/golden; from a worktree they land in the overlay
                                                    ~/mcwt/s-<name>/oracle/golden-overlay until land.py promotes them
  remote.py mutate FILE --test T... [-n N] [--vm]   sync + mutate.py on the VM; fetches the report dir back
  remote.py status [--vm]                           free disk (first line), load, running jobs, goldens, golden overlays + size,
                                                    the VM's rustc against the pin (rust-toolchain.toml; WARNING on a mismatch)
  remote.py clean [--vm] [--days N]                 remove old snapshot / mutation worktrees, targets and bundles
  remote.py disk JOB [COUNT] [--vm]                 dry-run of the disk guard: the estimate for JOB (mutate: COUNT workers,
                                                    capture: COUNT suites or "all"), the free space, the deletable dirs
  remote.py attach JOBID [--vm]                     re-attach to the output of a job that is still running
  remote.py promote NAME... [--vm]                  promote the golden overlays of worktrees NAME (agent-<id>) into the VM's
                                                    shared dir (land.py does this after a merge; this is the retry)
  remote.py clean-merged [--vm]                     remove the snapshots / targets (s-agent-*, target-s-agent-*) of agents
                                                    whose branch is merged into main or gone (land.py runs it at start and end)
  remote.py clean-agent [--vm]                      delete this checkout's agent target dirs (target-s-agent-<id>*) on the VM
                                                    unless a running process uses one (preland.py runs it after its jobs)
  remote.py nightly [--vm azure]                    the newest nightly full-gate report (HZW-5, nightly.py runs on the VM at 09:00 UTC;
                                                    nightly_install.py sets it up). The PC's main reaches the VM by `remote.py sync main`

Jobs run detached on the VM (setsid nohup), so a dropped ssh connection or ctrl-C does not kill them; `attach` picks
the output up again. Heavy runs take the D189 slots on the VM (/tmp/mcwt-locks, MCR_HEAVY_SLOTS), so they queue
behind other jobs there. mutate / capture / verify / test refuse to start when the VM has less free disk than the job's
estimate (DISK_NEED_GB; --force-disk overrides) and name the dirs that can go; mutate removes its extra target dirs
afterwards (D1: the GCP VM is capped at 250 GB and filled up twice). Reports come back to U:/mcwt/reports/ (worktree.WT / "reports").

Golden overlays (golden_paths.py, docs/ref/ORACLE.md): a job started from a worktree captures into that snapshot's own
oracle/golden-overlay (jobs from the main checkout get MCR_GOLDEN_OVERLAY=0 and write the shared dir); tests read the overlay
first. A capture's disk estimate adds the overlay copy of each suite's shared golden; `status` / the guard list the overlays;
`clean` and the guard never delete a snapshot whose overlay still holds files; land.py promotes them (promote_overlays).

`--vm auto` (test and clippy; their default, and the only form agents use: never name a VM): the least loaded VM (choose_vm).
The probe reads the VM's testpar jobs (running + waiting for a slot), cores and load; the rank is jobs per slot (plus the jobs
this PC booked since the probe), then load per core, then free space; disk only gates. A checkout keeps the VM that already
holds its target dir unless that VM's heavy slot is busy and another VM has a free one (2026-11-23; job size classes LIGHT / HEAVY: allowed_vms); a job that reads no golden file goes
to a VM without the goldens first (none today). The VMs must hold the goldens (GOLDENS_VMS) and pass the guard. A NEW agent
target dir needs its booking (new_target_gb: 1.3 x the biggest live agent target dir on that VM, NEW_TARGET_GB when none) plus
NEW_TARGET_HEADROOM_GB free after the other bookings; the booking shrinks as the dir fills (du in the probe) and a
dir that never appears lapses after RESERVE_TTL_S. Decisions and bookings run under a short cache_lock (never across an ssh; a busy lock is gone around after 20 s, never a failure).
`--no-goldens` marks a test job that reads no golden file (preland.py runs its plain crates that way).
"""
import argparse
import contextlib
import json
import os
import random
import re
import secrets
import shlex
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import vm_disk  # noqa: E402  (leases, the lean profile exports, the budget: docs/ref/VM-DISK.md)
import verify  # noqa: E402  (CLIPPY_PASSES: one definition for the land's clippy and the agents')
import worktree  # noqa: E402
import perfbench  # noqa: E402  (SCENES / resolve_phases: the perf phase lists)
import rust_pin  # noqa: E402  (the one Rust version: rust-toolchain.toml; status checks each VM against it)

ROOT = worktree.ROOT
# heavy slots of the OVH VM: 2 at 32 vCPU (1 if it is ever cut back to 16). The one number to change.
OVH_SLOTS = 2
VMS = {
    "gcp": {"user": "mc-rs-gcp", "host": "136.87.183.194", "key": "~/.ssh/gcp_build", "slots": 2, "jobs": 8, "floor_gb": 40},  # mcrs-build, us-west1-b, 16 vCPU / 47 GB / 377 GB, Ubuntu 24.04 (2026-11-06). RETIRING 2026-11-22 (credit limit): draining jobs only, no new work
    "oracle": {"user": "ubuntu", "host": "147.224.55.70", "key": "~/.ssh/oracle_build.key", "slots": 1, "jobs": 10, "floor_gb": 25},  # 20 vCPU / 47 GB, 193 GB and cannot grow: a smaller floor. Auto overflow after civo since 2026-11-23 (1 slot x 10; it was 2 x 10 and out of AUTO_VMS from 2026-11-12 to 11-22); the perf PMU stays here
    "civo": {"user": "ubuntu", "host": "212.2.243.132", "key": "~/.ssh/civo_build", "slots": 1, "jobs": 8, "floor_gb": 40},  # Civo, 16 vCPU / 29 GB, Ubuntu 24.04 (jobs 14 -> 8 on 2026-11-23: load ~107 on 16 vCPU, server timing tests hit the 600 s limit), 73 GB root + 296 GB /data (/home and /tmp are bind mounts of it) (2026-11-19)
    "aws": {"user": "ubuntu", "host": "3.144.251.75", "key": "~/.ssh/aws_build", "slots": 1, "jobs": 6, "floor_gb": 40},  # EC2 c7i.2xlarge-class 8 vCPU / 15 GB, us-east-2, 968 GB root, Ubuntu 24.04, temporary (credit): 2026-11-22..11-27
    "akamai": {"user": "mcrs", "host": "172.232.171.164", "key": "~/.ssh/akamai_build", "slots": 1, "jobs": 3, "floor_gb": 10, "weight": 4, "small": True},  # Akamai/Linode, 4 vCPU / 15 GB + 8 GB swap, 161 GB root, Ubuntu 24.04 (2026-11-23). About 4x slower than civo ("weight": its queue counts 4x); auto overflow, last
    "ovh": {"user": "ubuntu", "host": "40.160.15.198", "key": "~/.ssh/ovh_build", "slots": OVH_SLOTS, "jobs": 8, "floor_gb": 40},  # OVH, 32 vCPU / 61 GB, 400 GB root + 500 GB /data (/home and /tmp bind mounts, like civo), 8 GB swap, new instance 2026-11-23 (the first one, 16 vCPU at 135.148.170.55, was replaced), Ubuntu 24.04, 400 GB root + 500 GB /data (/home and /tmp are bind mounts of it, like civo) (2026-11-23). May grow to 32 vCPU: change OVH_SLOTS (jobs 12 -> 8 on 2026-11-23: two land checks at once ran every cargo and testpar at the whole machine's size, server timing tests timed out; see slot_cores)
    "azure": {"user": "azureuser", "host": "20.3.145.205", "key": "~/.ssh/mcrs-build_key.pem"},  # D16as_v6, x86_64, 16 vCPU / 62 GB (2026-10-28)
    "ibm": {"user": "ubuntu", "host": "174.37.175.82", "key": "~/.ssh/ibm_build", "slots": 2, "jobs": 8, "floor_gb": 40},  # IBM VPC bx2d-16x64, Dallas 1, 16 vCPU / 62 GB, 559 GB local NVMe (/home, /tmp; wiped on a STOP), Ubuntu 24.04 (2026-11-12, $200 credit). RETIRED 2026-11-19: see RETIRED_VMS
}
RETIRED_VMS = {"ibm": "2026-11-20"}  # VM name -> the day it is deleted. Off AUTO_VMS and GOLDENS_VMS since 2026-11-19; an explicit
# `--vm ibm` still works until that day, then it refuses (retired_message). Its disks are not touched by this code.
DEFAULT_SLOTS, DEFAULT_JOBS = 2, 8  # heavy slots per VM and CARGO_BUILD_JOBS per slot when a VMS row has no "slots" / "jobs"
# 2026-11-11 (docs/decisions/pending/compute-efficiency.md item 5): gcp 2 x 8 (16 vCPU, cpu pressure 76 %: a third slot adds nothing),
# oracle 2 x 10 (20 vCPU, idle). Measure again once the merged test binaries land: read `cpu some avg60` under a full queue (40-70 %).
DEFAULT_VM = "civo"  # the heavy-job VM when --vm is not given. gcp retiring 2026-11-22, credit limit (civo since 2026-11-22; GCP mcrs-build 2026-11-06..11-21; Azure 2026-10-28..11-05, before that "oracle", "aws")
REPO = "mc-rs"  # ~/mc-rs on the VM
REMOTE_WT = "mcwt"  # ~/mcwt: snapshots, targets, reports, jobs (what worktree.py derives from ROOT.parent)
REPORTS = worktree.WT / "reports"

# Disk the VM must have free before a job starts, in GB (D1). mutate: per worker (each builds its own target dir, 11-18 GB);
# capture: per suite (the golden is written twice, plus the world work dirs), a whole-set capture needs CAPTURE_ALL_GB;
# verify / test: their snapshot target dirs (release + checked, perf layer).
DISK_NEED_GB = {"mutate": 15, "capture": 1, "verify": 20, "test": 10}
CAPTURE_ALL_GB = 50
CAPTURE_ALL_SUITES = 40
GZ_RATIO = 8  # a shared golden kept as <name>.golden.gz is recaptured plain (about this much bigger)
GB = 1 << 30
LOW_FREE_GB = 50  # `status` / `clean` flag a VM below this
AUTO = "auto"
AUTO_VMS = ("civo", "ovh", "oracle", "akamai")  # the candidates of `--vm auto`, in overflow order (AUTO_TIER). ovh in 2026-11-23 (new instance 40.160.15.198, 32 vCPU, 2 slots x 12, goldens from oracle). oracle + akamai in 2026-11-23 (civo's heavy slot is the only one most of the time). aws out 2026-11-23 (account suspended by AWS; its VMS row stays). aws in 2026-11-22. gcp left 2026-11-22 (retiring, credit limit: no new work). civo in 2026-11-19 (16 vCPU / 29 GB, the full golden set; docs/CLOUD.md "Civo build VM"). oracle out 2026-11-12..22 (193 GB: goldens 68 GB + one agent target fill it); ibm out 2026-11-19 (retired, RETIRED_VMS)
# the VMs whose golden dir is complete (the oracle_* tests need every suite). Measured 2026-10-25: aws 666 entries (all
# suites); oracle 544 entries, 542 of the suites (124 world suites missing, e.g. worldbonus*, worldcov3*). Set this when
# oracle is filled; `remote.py status` shows the counts.
GOLDENS_VMS = ("oracle", "civo", "ovh", "akamai")  # ovh + akamai in 2026-11-23: goldens rsynced oracle -> VM (1165 entries, same names as civo; oracle has 1166). civo: goldens streamed GCP -> PC -> civo 2026-11-19 (docs/CLOUD.md); aws and gcp out; ibm left 2026-11-19 with its retirement
NEW_TARGET_GB = {"test": 70, "clippy": 7}  # room a NEW agent target dir books, GB (2^30). Measured 2026-11-10: the three dirs of one
# agent (test + clippy + clippy-perf) reach ~70 GB (the 2026-10-26 figure, 31.2 GiB, predates the perf layer)
TARGET_MEASURE_FACTOR = 1.3  # a new test target dir books this times the biggest live agent target dir on its VM (new_target_gb)
MIN_TEST_TARGET_GB = 15  # ... but never less
BOOKING_SEEN_S = 45  # a job booked up to this long before the probe may not show in its testpar count yet (sync, snapshot)
JOB_BOOKING_TTL_S = 180  # a job booking counts for the queue this long
NEW_TARGET_HEADROOM_GB = 5  # a new target dir starts when its booking and this much more are free after the other bookings
PROBE_TTL_S = 60  # a VM's free disk, golden count and target dir sizes are reused this long (else one ssh per probe)
RESERVE_TTL_S = 600  # a booking whose target dirs have not appeared lapses after this (a started build shows in du at once)
LOCK_STALE_S = 30  # the probe file's lock (cache_lock) is held for milliseconds (no ssh under it): one older than this, or whose holder pid is dead, is broken
LOCK_WAIT_S = 20  # a waiting job goes on WITHOUT the lock after this long (cache_lock yields False): contention never fails a job
LOCK_WRITE_WAIT_S = 5  # the lock wait of a probe write-back (a cache: skipped when the lock stays busy)
PROBE_SSH_TIMEOUT_S = 60  # one probe ssh is killed after this (a hung ssh must not stall a decision); the probe is cheap now (df, cat, ls), so this bounds a dead VM, not du
PROBE_CONNECT_S = 8  # ssh ConnectTimeout of a probe: a dead VM answers "no" in seconds, not 30 s x 3 tries
PROBE_ALL_S = 90  # probe_all waits this long for all the VMs; one that has not answered falls back to its last known probe (stale_probe), else None
PROBE_STALE_S = 1800  # a probe that fails (slow disk, hung ssh) is replaced by the last known values when those are younger than this
SIZES_REFRESH_MIN = 10  # the VM-side size cache (PROBE_SIZES) is refreshed in the background when older than this many minutes
CACHE_READ_RETRY_S = 10  # a torn / momentarily unreadable probe file is re-read for this long
CACHE_WRITE_RETRY_S = 10  # a refused replace of the probe file is retried for this long
PROBE_FILE = worktree.WT / "vm-probe-cache.json"  # probes and bookings, shared by the checkouts on this PC
# The probe must stay cheap on a VM whose disk is saturated (2026-11-22: `du` over ~17 agent target dirs timed out and "civo does not
# answer" failed most prelands): only df, a directory listing and a read of a cache file run on the job's critical path. The sizes of the
# target dirs and the golden count come from ~/mcwt/.probe-sizes, which a nice'd, detached `du` refreshes in the background (at most one at
# a time, when the file is older than SIZES_REFRESH_MIN minutes); a dir the cache does not know yet reads as 0 KiB.
PROBE_SIZES = "$HOME/mcwt/.probe-sizes"
PROBE_REFRESH_SH = r"""
C="$HOME/mcwt/.probe-sizes"
{
  echo "GOLDENS $(ls "$HOME/mc-rs/oracle/golden" 2>/dev/null | wc -l)"
  cd "$HOME/mcwt" 2>/dev/null && for d in target-*; do [ -d "$d" ] && echo "DIR $(du -sk "$d" 2>/dev/null | cut -f1) $d"; done
  [ -d /tmp/mcwt-sccache ] && echo "DIR $(du -sk /tmp/mcwt-sccache 2>/dev/null | cut -f1) /tmp/mcwt-sccache"
  true
} > "$C.tmp" 2>/dev/null && mv -f "$C.tmp" "$C"
rmdir "$C.run" 2>/dev/null
"""
PROBE_SH = (
    'C="%s"\n' % PROBE_SIZES
    # the golden count: the cached line, else one readdir
    + 'g=$(grep -m1 "^GOLDENS " "$C" 2>/dev/null); echo "${g:-GOLDENS $(ls "$HOME/%s/oracle/golden" 2>/dev/null | wc -l)}"\n' % REPO
    + 'df -B1 -P "$HOME" | tail -1\n'
    # target dirs: names from a listing, sizes from the cache (0 when unknown)
    + 'cd "$HOME/%s" 2>/dev/null && for d in target-*; do [ -d "$d" ] && echo "DIR $(awk -v n="$d" \'$1=="DIR" && $3==n {print $2}\' "$C" 2>/dev/null | head -1 | grep . || echo 0) $d"; done\n' % REMOTE_WT
    + '[ -d /tmp/mcwt-sccache ] && echo "DIR $(awk -v n=/tmp/mcwt-sccache \'$1=="DIR" && $3==n {print $2}\' "$C" 2>/dev/null | head -1 | grep . || echo 0) /tmp/mcwt-sccache"\n'
    # the background refresh: one at a time (mkdir lock, broken after 60 min), detached from this ssh, lowest CPU and IO priority
    + '[ -n "$(find "$C.run" -maxdepth 0 -mmin +60 2>/dev/null)" ] && rmdir "$C.run" 2>/dev/null\n'
    + 'if [ -z "$(find "$C" -mmin -%d 2>/dev/null)" ] && mkdir "$C.run" 2>/dev/null; then\n' % SIZES_REFRESH_MIN
    + '  R=$(cat <<\'MCWT_REFRESH_EOF\'\n' + PROBE_REFRESH_SH + 'MCWT_REFRESH_EOF\n  )\n'
    + '  $(command -v setsid) nohup nice -n 19 $(command -v ionice >/dev/null 2>&1 && echo ionice -c3) bash -c "$R" >/dev/null 2>&1 </dev/null &\nfi\n'
    # the load of the VM: 1-minute load average, cores, and the testpar jobs there (running + waiting for a slot; anchored,
    # so the `bash -c` wrapper of a job, which holds the same words, does not count twice)
    + 'echo "LOAD $(cut -d" " -f1 /proc/loadavg) $(nproc) $(pgrep -fc "^python3 -I tools/scripts/testpar.py --root")"\ntrue\n')
CLEAN_AGENT_SH = r"""
cd "$HOME/mcwt" 2>/dev/null || exit 0
for d in "target-$NAME" "target-$NAME"-*; do
  [ -d "$d" ] || continue
  if in_use "$d"; then echo "kept $d (a running process uses it)"; continue; fi
  rm -rf "$d" && echo "removed $d"
done
"""
# Dirs under ~/mcwt the guard may offer for deletion, with how long they must have been idle (minutes): a mutation
# target dir (target<N>) 30 min, a porter agent's snapshot or target dir (s-agent-*, target-s-agent-*) 30 min (2 h until 2026-11-10).
DELETABLE = ((re.compile(r"target\d+"), 30), (re.compile(r"target-s-agent-.+"), 30), (re.compile(r"s-agent-.+"), 30))


# ---------------------------------------------------------------- ssh plumbing
def retired_message(vm, today=None):
    """The refusal for a VM retired on or before `today` (YYYY-MM-DD, default now), else None. ISO dates compare as text."""
    day = time.strftime("%Y-%m-%d") if today is None else today
    if vm in RETIRED_VMS and day >= RETIRED_VMS[vm]:
        return f"remote.py: VM '{vm}' was retired and deleted on {RETIRED_VMS[vm]}: use --vm civo (docs/CLOUD.md)"
    return None


def _ssh_base(vm):
    msg = retired_message(vm)
    if msg:
        raise SystemExit(msg)
    c = VMS[vm]
    if not c["host"]:
        raise SystemExit(f"remote.py: VM '{vm}' has no host yet (placeholder row in VMS)")
    key = str(Path(c["key"]).expanduser())
    return key, f"{c['user']}@{c['host']}"


def _opts(key, connect_timeout=30):
    return ["-i", key, "-o", "StrictHostKeyChecking=accept-new", "-o", "ServerAliveInterval=20",
            "-o", "ServerAliveCountMax=6", "-o", f"ConnectTimeout={connect_timeout}", "-o", "BatchMode=yes"]


def ssh(vm, cmd, stdin=None, check=True, retries=3, timeout=None, connect_timeout=30):
    """Runs `cmd` (a bash string) on the VM; returns (rc, stdout bytes, stderr bytes). Retries ssh-level failures (255).
    `timeout` (seconds, per attempt): an ssh that hangs (a half-dead connection) is killed and counts as an ssh-level
    failure (255), so a poll never blocks for hours (2026-10-31: a land waited 3 h for a job that had long finished)."""
    key, dest = _ssh_base(vm)
    for attempt in range(retries):
        try:
            p = subprocess.run(["ssh", *_opts(key, connect_timeout), dest, cmd], input=stdin, capture_output=True, timeout=timeout)
        except subprocess.TimeoutExpired:
            p = subprocess.CompletedProcess([], 255, b"", f"ssh timed out after {timeout}s".encode())
        if p.returncode != 255 or attempt == retries - 1:
            break
        time.sleep(3 * (attempt + 1))
    if check and p.returncode != 0:
        raise SystemExit(f"[remote] ssh {vm} failed ({p.returncode}): {cmd[:200]}\n{p.stderr.decode(errors='replace')[-2000:]}")
    return p.returncode, p.stdout, p.stderr


SCP_TIMEOUT_S = 1800  # a hung scp is killed after this (a result fetch is small; the sync bundle is the big one)


def scp_to(vm, local, remote):
    key, dest = _ssh_base(vm)
    try:
        p = subprocess.run(["scp", *_opts(key), str(local), f"{dest}:{remote}"], capture_output=True, text=True, timeout=SCP_TIMEOUT_S)
    except subprocess.TimeoutExpired:
        raise SystemExit(f"[remote] scp to {vm} timed out after {SCP_TIMEOUT_S}s")
    if p.returncode != 0:
        raise SystemExit(f"[remote] scp to {vm} failed: {p.stderr[-1500:]}")


def scp_from(vm, remote, local, recursive=False):
    key, dest = _ssh_base(vm)
    args = ["scp", *_opts(key)] + (["-r"] if recursive else []) + [f"{dest}:{remote}", str(local)]
    try:
        p = subprocess.run(args, capture_output=True, text=True, timeout=SCP_TIMEOUT_S)
    except subprocess.TimeoutExpired:
        return False
    return p.returncode == 0


def sh(*args):
    return subprocess.run(args, cwd=ROOT, capture_output=True, text=True)


def git(*args, env=None, check=True):
    p = subprocess.run(["git", *args], cwd=ROOT, capture_output=True, text=True, env=env)
    if check and p.returncode != 0:
        raise SystemExit(f"[remote] git {' '.join(args)} failed: {p.stderr[-1500:]}")
    return p.stdout.strip()


# ---------------------------------------------------------------- git: snapshot commit and sync
def snapshot_commit():
    """HEAD when the tree is clean; otherwise a temporary commit (parent HEAD) of the whole tree - tracked edits and new
    files, minus .gitignore'd ones - made with a throwaway index. Nothing in the real index, branches or stash changes."""
    if not git("status", "--porcelain"):
        return git("rev-parse", "HEAD")
    with tempfile.TemporaryDirectory() as td:
        env = dict(os.environ, GIT_INDEX_FILE=str(Path(td) / "index"))
        git("read-tree", "HEAD", env=env)
        git("add", "-A", env=env)
        tree = git("write-tree", env=env)
    env = dict(os.environ, GIT_AUTHOR_NAME="remote.py", GIT_AUTHOR_EMAIL="remote@localhost",
               GIT_COMMITTER_NAME="remote.py", GIT_COMMITTER_EMAIL="remote@localhost")
    return git("commit-tree", tree, "-p", "HEAD", "-m", "remote.py snapshot of uncommitted work", env=env)


FETCH_LOCK = "mcrs-fetch.lock"


def fetch_on_vm(vm, bundle_name, spec):
    """Fetches the bundle into the VM repo under its flock: parallel syncs (preland's clippy, tests, tests-plain) map
    their branch refs to the same refs/pc/branch-<name> on the VM, and git refuses the second update of a locked ref
    ("cannot lock ref"). Commit refs are per process and need no lock; the lock only serialises the fetches."""
    ssh(vm, f"cd ~/{REPO} && flock ~/{REPO}/.git/{FETCH_LOCK} git fetch -q /tmp/{bundle_name} {spec} && rm -f /tmp/{bundle_name}")


def sync(vm, commits):
    """Makes sure every commit in `commits` (shas) exists in the VM repo: an incremental bundle against the commits the
    VM already has. Each gets a ref refs/pc/<sha> there so gc keeps it."""
    need = []
    for c in commits:
        rc, _, _ = ssh(vm, f"cd ~/{REPO} && git cat-file -e {c}^{{commit}}", check=False)
        if rc != 0:
            need.append(c)
    if not need:
        return
    # tips the VM has that we know too: exclude their history from the bundle
    _, out, _ = ssh(vm, f"cd ~/{REPO} && git for-each-ref --format='%(objectname)'")
    # (distinct tips, at most 400: Windows refuses a command line over 32k characters - WinError 206 with the many refs/pc/* of a busy VM)
    have = [s for s in dict.fromkeys(out.decode().split()) if sh("git", "cat-file", "-e", s + "^{commit}").returncode == 0][:400]
    refs = []
    # per-process ref names too: parallel syncs of the same commit deleted each other's refs/pc/<sha> mid-bundle
    tag = f"{os.getpid()}-{time.time_ns() % 1_000_000:06d}"
    for c in need:
        name = f"refs/pc/{c[:12]}-{tag}"
        git("update-ref", name, c)
        refs.append(name)
    # the named branches too (main and the current one), so later syncs share more history
    for b in ("main", git("rev-parse", "--abbrev-ref", "HEAD")):
        if b != "HEAD" and sh("git", "rev-parse", "--verify", "-q", b).returncode == 0:
            refs.append("refs/heads/" + b)
    refs = sorted(set(refs))
    # unique per process: preland syncs clippy, tests and tests-plain at once, and a shared name let one job delete the
    # bundle while another was still copying it ("scp: stat local ... No such file")
    bundle = Path(tempfile.gettempdir()) / f"mcrs-{vm}-{need[0][:8]}-{os.getpid()}-{time.time_ns() % 1_000_000:06d}.bundle"
    # (the revs go in on stdin: with hundreds of agent refs on the VM the command line passed the Windows limit of 32 K)
    rev_lines = "\n".join([*refs, *[f"^{s}" for s in have]]) + "\n"
    p = subprocess.run(["git", "bundle", "create", str(bundle), "--stdin"], cwd=ROOT, input=rev_lines, capture_output=True, text=True)
    if p.returncode != 0:
        # nothing new beyond `have` for the branch refs is fine; a real failure has no usable bundle
        if not bundle.exists():
            # another checkout's sync can land the same commits between our check and `have` (an agent's snapshot
            # carries main): then the bundle is empty and the VM already has everything
            if "empty bundle" in p.stderr and all(
                    ssh(vm, f"cd ~/{REPO} && git cat-file -e {c}^{{commit}}", check=False)[0] == 0 for c in need):
                print(f"[remote] {vm} already has the commits (synced meanwhile)", flush=True)
                return
            raise SystemExit(f"[remote] git bundle failed: {p.stderr[-1500:]}")
    size = bundle.stat().st_size / 1e6
    print(f"[remote] bundle {size:.1f} MB -> {vm}", flush=True)
    scp_to(vm, bundle, f"/tmp/{bundle.name}")
    heads = {ln.split()[1] for ln in git("bundle", "list-heads", str(bundle)).splitlines() if len(ln.split()) > 1}
    refs = [r for r in refs if r in heads]
    spec = " ".join(f"+{r}:{r if r.startswith('refs/pc/') else 'refs/pc/branch-' + r[len('refs/heads/'):].replace('/', '-')}" for r in refs)
    fetch_on_vm(vm, bundle.name, spec)
    bundle.unlink(missing_ok=True)
    for c in need:
        git("update-ref", "-d", f"refs/pc/{c[:12]}-{tag}", check=False)


# ---------------------------------------------------------------- detached jobs
SNAP_PREP = r"""
set -e
snap="$HOME/mcwt/$SNAPNAME"
# preland's parallel jobs can prepare the same snapshot at once: serialise the git part (two checkouts in one worktree
# collided on its index.lock, 2026-10-27)
mkdir -p "$HOME/mcwt"; exec 9>"$snap.preplock"; flock 9
if [ -e "$snap/.git" ]; then git -C "$snap" checkout -q --detach -f "$SHA"; git -C "$snap" clean -fdq -e target -e oracle/golden -e oracle/golden-overlay -e vendor-private -e reference -e tools/rust -e tools/jdk -e tools/bin -e oracle/build;
else mkdir -p "$HOME/mcwt"; git -C "$HOME/mc-rs" worktree prune; rm -rf "$snap"; git -C "$HOME/mc-rs" worktree add -q --detach "$snap" "$SHA"; fi
for l in oracle/golden vendor-private reference tools/rust tools/jdk tools/bin; do
  [ -e "$snap/$l" ] || { mkdir -p "$(dirname "$snap/$l")"; ln -s "$HOME/mc-rs/$l" "$snap/$l"; }
done
exec 9>&-
# golden overlay (golden_paths.py): a worktree's captures stay in its own snapshot until land.py promotes them. A verify
# snapshot (OVERLAY_SRC set) borrows the working copy's overlay by symlink; any other symlink there is a stale one.
ov="$snap/oracle/golden-overlay"
[ -L "$ov" ] && rm -f "$ov"
if [ -n "${OVERLAY_SRC:-}" ] && [ -d "$OVERLAY_SRC/oracle/golden-overlay" ] && [ "$OVERLAY_SRC" != "$snap" ] && [ ! -e "$ov" ]; then
  ln -s "$OVERLAY_SRC/oracle/golden-overlay" "$ov"
fi
cd "$snap"
export MCR_WT="$HOME/mcwt"
. ./tools/env.sh
"""


def overlay_mode():
    """"1" when this checkout is a linked worktree (its captures go to the snapshot's golden overlay), "0" for the main
    checkout (captures go to the shared dir ~/mc-rs/oracle/golden)."""
    return "0" if worktree.main_root().resolve() == ROOT.resolve() else "1"


def job_id(kind):
    """kind, the time to the second, and a random tag. The time alone is not unique: preland starts its clippy and test
    jobs at the same moment, and two jobs with one id shared a job dir (2026-10-28: the second `cat > job.sh` replaced the
    script the first bash was still reading -> "job.sh: line 11: syntax error near unexpected token `do'", exit 2)."""
    return f"{kind}-{time.strftime('%m%d-%H%M%S')}-{secrets.token_hex(3)}"


# ---------------------------------------------------------------- stale artifacts: swept before each job
# Every rebuild after a merge leaves the previous hash's artifacts in <target>/<profile>/deps (8 copies of one test binary
# were seen; agent targets reached 100-275 GB). Before a job, the deps dirs of this checkout's own target dirs keep the
# SWEEP_KEEP newest hashes per artifact stem (by mtime). An older hash goes only when its newest file is older than
# SWEEP_MIN_AGE_S (a live hash is touched by every build). One hash is judged ONCE, over all its files: cargo names one
# hash's files differently (libfoo-<h>.rlib, libfoo-<h>.rmeta, foo-<h>.d, foo-<h> for a bin; fingerprint / build units
# foo-<h>), so names are normalised first (leading "lib" off library artifacts, '_' -> '-'). A stale hash loses ALL its files
# plus its <profile>/.fingerprint and <profile>/build units together, or none of them: an .rlib deleted while its fingerprint
# stays makes later builds fail with E0463 (2026-11-15, twice). Other targets are never touched. The sweep is OPT-IN:
# it runs only with MCRS_SWEEP=1 (2026-11-16: it still corrupted cargo targets, E0463 / E0460). MCRS_NO_SWEEP=1 also
# turns it off, and wins over MCRS_SWEEP.
SWEEP_KEEP = 2
SWEEP_MIN_AGE_S = 6 * 3600
ARTIFACT_RE = re.compile(r"^(.+?)-([0-9a-f]{16})(\..*)?$")  # <stem>-<16-hex metadata hash>[.ext]
LIB_EXTS = (".rlib", ".rmeta", ".so", ".dylib", ".a")
UNIT_DIRS = (".fingerprint", "build")
SWEEP_LIST_SH = r"""
cd "$HOME/mcwt" 2>/dev/null || exit 0
echo "NOW $(date +%s)"
for t in TARGETS; do
  [ -d "$t" ] || continue
  for d in "$t"/*/deps "$t"/*/*/deps; do
    [ -d "$d" ] || continue
    find "$d" -maxdepth 1 -type f -printf '%p\t%T@\t%s\n'
    p="${d%/deps}"
    for u in "$p/.fingerprint" "$p/build"; do
      [ -d "$u" ] && find "$u" -mindepth 1 -maxdepth 1 -type d -printf '%p\t%T@\t0\n'
    done
  done
done
"""


def artifact_key(name):
    """(normalised stem, hash, is_library_artifact) of a file / unit name, or None without a hash. A library artifact
    (.rlib / .rmeta / .so ...) loses its leading "lib"; '_' in the stem becomes '-'.
    >>> artifact_key("libeframe-0123456789abcdef.rlib"), artifact_key("eframe-0123456789abcdef.d"), artifact_key("eframe-0123456789abcdef")
    (('eframe', '0123456789abcdef', True), ('eframe', '0123456789abcdef', False), ('eframe', '0123456789abcdef', False))
    >>> artifact_key("libegui_glow-0123456789abcdef.rmeta"), artifact_key("libc-0123456789abcdef.d"), artifact_key("libfoo.rlib")
    (('egui-glow', '0123456789abcdef', True), ('libc', '0123456789abcdef', False), None)
    """
    m = ARTIFACT_RE.match(name)
    if not m:
        return None
    stem, h, ext = m.group(1), m.group(2), m.group(3) or ""
    lib = ext in LIB_EXTS
    if lib and stem.startswith("lib"):
        stem = stem[3:]
    return stem.replace("_", "-"), h, lib


def stale_hashes(entries, now, keep=SWEEP_KEEP, min_age=SWEEP_MIN_AGE_S):
    """{(stem, hash)} to delete from one deps dir (stem normalised, see artifact_key). `entries`: (file name, mtime) pairs of
    its files; a hash's mtime is the newest of ALL its files (libfoo-<h>.rlib, foo-<h>.d, foo-<h> ...). Per stem (libraries and
    other artifacts counted apart) the `keep` newest hashes stay; of the others, only those whose mtime is at least `min_age`
    seconds before `now` go. Names without a hash (libfoo.rlib, foo-fingerprint) never match.
    >>> sorted(stale_hashes([("foo-0123456789abcdef", 10), ("foo-fedcba9876543210.d", 30), ("foo-aaaaaaaaaaaaaaaa", 20),
    ...                       ("foo-bbbbbbbbbbbbbbbb.rlib", 5), ("bar-cccccccccccccccc", 1), ("libx.rlib", 99)], now=10**6))
    [('foo', '0123456789abcdef')]
    >>> sorted(stale_hashes([("libfoo-0123456789abcdef.rlib", 10), ("foo-0123456789abcdef.d", 900000), ("libfoo-aaaaaaaaaaaaaaaa.rlib", 20),
    ...                       ("libfoo-bbbbbbbbbbbbbbbb.rlib", 30), ("libfoo-bbbbbbbbbbbbbbbb.rmeta", 31)], now=10**6))
    [('foo', 'aaaaaaaaaaaaaaaa')]
    """
    newest = {}
    for name, mtime in entries:
        k = artifact_key(name)
        if k:
            stem, h, lib = k
            t, was_lib = newest.get((stem, h), (mtime, False))
            newest[(stem, h)] = (max(t, mtime), was_lib or lib)
    groups = {}
    for (stem, h), (t, lib) in newest.items():
        groups.setdefault((stem, lib), []).append((t, h))
    out = set()
    for (stem, _lib), hs in groups.items():
        for t, h in sorted(hs, reverse=True)[keep:]:
            if now - t >= min_age:
                out.add((stem, h))
    return out


def sweep_plan(text):
    """(paths, bytes) to delete for a SWEEP_LIST_SH listing: a "NOW <epoch>" line (the VM clock) and "<path>\\t<mtime>\\t<bytes>"
    lines (paths relative to ~/mcwt; deps files, and the unit dirs of <profile>/.fingerprint and <profile>/build). Per deps dir:
    every file of a stale hash (whatever its lib / bin name), plus that hash's fingerprint and build units (matched by
    normalised name, and guessed as <stem>-<hash> with '-' or '_' for listings without unit dirs). No NOW line means no clock
    to judge age by: nothing is deleted.
    >>> sweep_plan("NOW 1000000\\nt/debug/deps/foo-0123456789abcdef\\t10\\t100\\nt/debug/deps/foo-fedcba9876543210\\t30\\t200\\n"
    ...            "t/debug/deps/foo-aaaaaaaaaaaaaaaa\\t20\\t300\\nt/release/deps/foo-0123456789abcdef\\t10\\t1000\\n"
    ...            "t/release/deps/foo-fedcba9876543210\\t30\\t2000\\ngarbage\\n")
    (['t/debug/.fingerprint/foo-0123456789abcdef', 't/debug/build/foo-0123456789abcdef', 't/debug/deps/foo-0123456789abcdef'], 100)
    >>> txt = ("NOW 1000000\\n" + "".join(f"t/debug/deps/{n}\\t{t}\\t10\\n" for n, t in [
    ...   ("libfoo_bar-0123456789abcdef.rlib", 99), ("foo_bar-0123456789abcdef.d", 5000), ("libfoo_bar-aaaaaaaaaaaaaaaa.rlib", 10),
    ...   ("libfoo_bar-aaaaaaaaaaaaaaaa.rmeta", 11), ("foo_bar-aaaaaaaaaaaaaaaa.d", 12), ("libfoo_bar-cccccccccccccccc.rlib", 30)]) + "t/debug/.fingerprint/foo-bar-aaaaaaaaaaaaaaaa\\t10\\t0\\n")
    >>> sweep_plan(txt)
    (['t/debug/.fingerprint/foo-bar-aaaaaaaaaaaaaaaa', 't/debug/.fingerprint/foo_bar-aaaaaaaaaaaaaaaa', 't/debug/build/foo-bar-aaaaaaaaaaaaaaaa', 't/debug/build/foo_bar-aaaaaaaaaaaaaaaa', 't/debug/deps/foo_bar-aaaaaaaaaaaaaaaa.d', 't/debug/deps/libfoo_bar-aaaaaaaaaaaaaaaa.rlib', 't/debug/deps/libfoo_bar-aaaaaaaaaaaaaaaa.rmeta'], 30)
    """
    now = None
    dirs = {}
    for line in text.splitlines():
        if line.startswith("NOW "):
            try:
                now = float(line.split()[1])
            except (IndexError, ValueError):
                pass
            continue
        parts = line.split("\t")
        if len(parts) != 3 or "/" not in parts[0]:
            continue
        d, base = parts[0].rsplit("/", 1)
        dirs.setdefault(d, []).append((base, float(parts[1]), int(parts[2])))
    if now is None:
        return [], 0
    paths, total = set(), 0
    for d, files in dirs.items():
        if d.rsplit("/", 1)[-1] in UNIT_DIRS:
            continue
        profile = d.rsplit("/", 1)[0] if "/" in d else None
        stale = stale_hashes([(b, t) for b, t, _ in files], now)
        for b, _, size in files:
            k = artifact_key(b)
            if k and k[:2] in stale:
                paths.add(f"{d}/{b}")
                total += size
        if profile is None:
            continue
        for stem, h in stale:
            names = {f"{stem}-{h}", f"{stem.replace('-', '_')}-{h}"}
            for unit in UNIT_DIRS:  # units listed in the profile: matched by normalised name (mixed '-' / '_' spellings)
                for ub, _, _ in dirs.get(f"{profile}/{unit}", []):
                    m = ARTIFACT_RE.match(ub)
                    if m and m.group(2) == h and m.group(1).replace("_", "-") == stem:
                        paths.add(f"{profile}/{unit}/{ub}")
                for name in names:
                    paths.add(f"{profile}/{unit}/{name}")
    return sorted(paths), total


def sweep_target(vm, name):
    """Before a job of checkout `name` on `vm`: deletes the stale artifacts of this checkout's own target dirs (sweep_plan).
    A target that does not exist is skipped (nothing printed); otherwise prints "[sweep] freed N GB"."""
    if os.environ.get("MCRS_NO_SWEEP") == "1":
        return
    if os.environ.get("MCRS_SWEEP") != "1":
        print("[sweep] off (set MCRS_SWEEP=1)", flush=True)
        return
    targets = [f"target-{name}", f"target-{name}-clippy", f"target-{name}-clippy-perf", f"target-{name}-perf"]
    script = SWEEP_LIST_SH.replace("TARGETS", " ".join(shlex.quote(t) for t in targets))
    rc, out, _ = ssh(vm, "bash -s", stdin=script.encode(), check=False)
    if rc != 0 or b"\t" not in out:
        return
    paths, total = sweep_plan(out.decode(errors="replace"))
    if paths:
        rc, _, _ = ssh(vm, 'cd "$HOME/mcwt" && xargs -0 rm -rf --', stdin=b"\0".join(p.encode() for p in paths), check=False)
        if rc != 0:
            total = 0
    print(f"[sweep] freed {total / GB:.1f} GB", flush=True)


def start_job(vm, kind, snapname, sha, body, env=None):
    """Starts `body` (bash) detached in snapshot ~/mcwt/<snapname> at <sha>; returns the job id. `env` (name -> value, the
    value may use $HOME) is exported first; MCR_GOLDEN_OVERLAY (see overlay_mode) always is. The job dir is made with a
    plain mkdir: an id already in use fails the start (ssh exits non-zero) instead of overwriting that job's script."""
    job = job_id(kind)
    exports = "".join(f'export {k}="{v}"\n' for k, v in {"MCR_GOLDEN_OVERLAY": overlay_mode(), **vm_disk.lean_env(kind), **(env or {})}.items())  # lean_env: no debug info in a VM's test / lint builds
    lease = f'export MCR_JOB_LEASE="$HOME/mcwt/jobs/{job}/lease"; touch "$MCR_JOB_LEASE"\n'  # the follower's polls renew it; testpar's queue wait ends when it ages (queue_lease_expired)
    script = (f"export SNAPNAME={shlex.quote(snapname)} SHA={sha}\n" + exports + lease + SNAP_PREP + body +
              "\n")
    d = f"$HOME/mcwt/jobs/{job}"
    wrapper = (f"mkdir -p $HOME/mcwt/jobs && mkdir {d} && cat > {d}/job.sh && cd {d} && "
               f"(setsid nohup bash -c 'bash job.sh > log 2>&1; echo $? > done' < /dev/null > /dev/null 2>&1 &) && echo started")
    ssh(vm, wrapper, stdin=script.encode())
    return job


JOB_POLL_TIMEOUT_S = 90  # one poll's ssh (cat done + tail log) is killed after this
JOB_MAX_WAIT_S = 4 * 3600  # follow() gives up after this long without a `done` marker of a job that is still running (env MCR_JOB_MAX_WAIT_S overrides)
JOB_DEAD_GRACE_S = 300  # no process in the job dir and no `done` marker for this long = the job is dead (its wrapper was killed,
# or the VM's disk was full so `echo $? > done` failed; 2026-11-10: three waiters hung ~4 h on such jobs). follow() then exits 1.


def job_dir(job):
    return f"$HOME/mcwt/jobs/{job}"


def poll_cmd(job, off=0, tail_bytes=None):
    """The one ssh poll of a job. Its reply is a header line, then the log from byte `off` (or its last `tail_bytes`):
    `DONE <text of the done marker>` once the marker file exists (the text is empty when the marker's write failed), else
    `RUN 1` while a process has the job dir as its cwd (the job's wrapper always does) or `RUN 0` when none does."""
    d = job_dir(job)
    tail = f"tail -c {tail_bytes} {d}/log" if tail_bytes is not None else f"tail -c +{off + 1} {d}/log"
    return (f'd="{d}"; touch "$d/lease" 2>/dev/null; if [ -e "$d/done" ]; then printf "DONE %s\\n" "$(cat "$d/done" 2>/dev/null)"; else '
            f'w=$(readlink -f "$d" 2>/dev/null); a=0; for p in /proc/[0-9]*; do '
            f'if [ -n "$w" ] && [ "$(readlink "$p/cwd" 2>/dev/null)" = "$w" ]; then a=1; break; fi; done; '
            f'printf "RUN %s\\n" "$a"; fi; {tail} 2>/dev/null; true')


def parse_poll(out):
    """(state, value, log bytes) of a poll's reply: ("done", marker text, chunk), ("run", alive bool, chunk) or
    ("unknown", None, b"") when the reply has no header (the VM answered with something else)."""
    first, _, rest = out.partition(b"\n")
    words = first.decode(errors="replace").split()
    if words[:1] == ["DONE"]:
        return "done", " ".join(words[1:]), rest
    if words[:1] == ["RUN"]:
        return "run", words[1:] == ["1"], rest
    return "unknown", None, b""


def exit_code(marker):
    """The job's exit code from its done marker's text; 1 when the text is not a number (the marker was written empty)."""
    t = marker.strip()
    return int(t) if t.lstrip("-").isdigit() else 1


def job_result(vm, job, tail_bytes=4000):
    """(exit code or None, tail of the log) of a VM job: None while it has no `done` marker or the VM cannot be asked.
    One short ssh (the watchdog of land.py asks after a step timed out)."""
    try:
        rc, out, _ = ssh(vm, poll_cmd(job, tail_bytes=tail_bytes), check=False, retries=2, timeout=JOB_POLL_TIMEOUT_S)
    except (OSError, SystemExit):
        return None, ""
    if rc != 0:
        return None, ""
    state, value, chunk = parse_poll(out)
    if state == "done":
        return exit_code(value), chunk.decode(errors="replace")
    return None, chunk.decode(errors="replace")


SUMMARY = False  # set by main() for --summary / MCR_SUMMARY=1: follow() prints failures + result lines only
SUMMARY_CONTEXT = 30  # lines printed after a failure header / panic / compiler error
SUMMARY_MAX_LINES = 400  # printed lines cap (the rest stays in the log file)
_SUM_TRIGGER = re.compile(r"^---- .* stdout ----$|panicked at|^error(\[|:)|^failures:$|\[clippy\] .*FAILED|FAILED: ")
_SUM_OK_LINE = re.compile(r"^test .* \.\.\. ok$")
_SUM_ALWAYS = re.compile(r"^test result:|^\[remote\]|^\[clippy\]|^(CLIPPY|VERIFY|PRELAND) |\bFAILED\b")
_SUM_EMPTY_RESULT = re.compile(r"^test result: ok\. 0 passed")


class SummaryFilter:
    """The line filter of --summary: `feed(text)` returns the lines worth printing. A trigger line (a failed test's
    `---- x stdout ----` header, a panic, a compiler / clippy error, `failures:`) starts a context of SUMMARY_CONTEXT lines;
    result lines (`test result:`, `[remote]`, `CLIPPY ...`, anything FAILED) are always kept. Compile progress, `test x ... ok`
    and empty `test result: ok. 0 passed` lines are dropped; at most SUMMARY_MAX_LINES lines are printed (`dropped` counts the rest)."""

    def __init__(self):
        self.ctx = 0
        self.printed = 0
        self.dropped = 0
        self.partial = ""

    def feed(self, text, final=False):
        lines = (self.partial + text).split("\n")
        self.partial = "" if final else lines.pop()
        out = []
        for line in lines:
            if _SUM_OK_LINE.match(line) or _SUM_EMPTY_RESULT.match(line):
                continue
            if _SUM_TRIGGER.search(line):
                self.ctx = SUMMARY_CONTEXT
                keep = True
            elif self.ctx > 0:
                self.ctx -= 1
                keep = True
            else:
                keep = bool(_SUM_ALWAYS.search(line))
            if keep:
                if self.printed < SUMMARY_MAX_LINES:
                    out.append(line)
                    self.printed += 1
                else:
                    self.dropped += 1
        return out


def follow(vm, job, max_wait=None, dead_grace=None):
    """Streams the job's log until it ends; returns its exit code (1 when the job is dead or its marker is empty).
    Every poll reads the `done` marker first, so a finished job is never waited for. A job with no `done` marker and no
    process in its dir for `dead_grace` seconds (JOB_DEAD_GRACE_S) is dead: its log tail is printed and follow returns 1.
    Watchdog: after `max_wait` seconds (default JOB_MAX_WAIT_S / MCR_JOB_MAX_WAIT_S) of a live job without a marker it stops
    with a clear error (the job keeps running: remote.py attach). Every poll's ssh has a timeout."""
    off = 0
    fails = 0
    dead_since = None
    if max_wait is None:
        max_wait = float(os.environ.get("MCR_JOB_MAX_WAIT_S") or JOB_MAX_WAIT_S)
    if dead_grace is None:
        dead_grace = JOB_DEAD_GRACE_S
    deadline = time.time() + max_wait
    sink = SummaryFilter() if SUMMARY else None
    logf = None
    if sink is not None:
        REPORTS.mkdir(parents=True, exist_ok=True)
        logf = open(REPORTS / f"{job}.log", "ab")
        print(f"[remote] summary mode: full log {REPORTS / (job + '.log')} (failures and result lines below)", flush=True)

    def close(rc):
        if sink is not None:
            for ln in sink.feed("", final=True):
                print(ln)
            if sink.dropped:
                print(f"[remote] summary: {sink.dropped} more lines in {REPORTS / (job + '.log')}")
            logf.close()
        return rc

    try:
        while True:
            rc, out, _ = ssh(vm, poll_cmd(job, off), check=False, retries=1, timeout=JOB_POLL_TIMEOUT_S)
            if rc == 255:
                fails += 1
                if fails > 40:
                    raise SystemExit(f"[remote] lost the connection to {vm}; job {job} keeps running (remote.py attach {job} --vm {vm})")
                if time.time() > deadline:
                    raise SystemExit(f"[remote] WATCHDOG: no result of job {job} on {vm} after {max_wait:.0f}s and the VM does not "
                                     f"answer (remote.py attach {job} --vm {vm})")
                time.sleep(10)
                continue
            fails = 0
            state, value, chunk = parse_poll(out)
            if chunk:
                if sink is None:
                    sys.stdout.write(chunk.decode(errors="replace"))
                else:
                    logf.write(chunk)
                    logf.flush()
                    for ln in sink.feed(chunk.decode(errors="replace")):
                        print(ln)
                sys.stdout.flush()
                off += len(chunk)
            if state == "done":
                if not value.strip():
                    print(f"[remote] job {job} on {vm}: its done marker is empty (the VM's disk was full when it ended?); exit 1",
                          flush=True)
                return close(exit_code(value))
            if state == "run" and not value:
                now = time.time()
                if dead_since is None:
                    dead_since = now
                elif now - dead_since >= dead_grace:
                    print(f"\n[remote] job {job} on {vm} is DEAD: no process in its dir and no done marker for {dead_grace:.0f}s "
                          f"(the VM's disk was full, or the job was killed); exit 1. Log tail:", flush=True)
                    _, tail = job_result(vm, job)
                    print(tail[-2000:], flush=True)
                    return close(1)
            else:
                dead_since = None
            if time.time() > deadline:
                raise SystemExit(f"[remote] WATCHDOG: job {job} on {vm} has no done marker after {max_wait:.0f}s "
                                 f"(it keeps running: remote.py attach {job} --vm {vm})")
            time.sleep(8)
    except KeyboardInterrupt:
        raise SystemExit(f"\n[remote] detached; job {job} keeps running on {vm}: remote.py attach {job} --vm {vm}")


def run(vm, kind, snapname, sha, body, env=None):
    sweep_target(vm, snapname)  # stale artifacts of this checkout's target dirs go before the job starts
    job = start_job(vm, kind, snapname, sha, body, env)
    print(f"[remote] {vm} job {job} ({sha[:8]})", flush=True)
    return job, follow(vm, job)


# ---------------------------------------------------------------- disk guard (pure parts first, then the ssh parts)
def disk_estimate_gb(kind, n=1, suites=(), shadow_bytes=0):
    """Free GB a job needs: mutate n x 15, capture 1 per suite (50 for "all" or >= 40 suites), verify 20, test 10.
    A capture from a worktree writes an overlay copy of each suite while the shared golden stays until land.py promotes
    it: `shadow_bytes` (the shared goldens of those suites) is added, rounded up to whole GB.
    >>> [disk_estimate_gb("mutate", 8), disk_estimate_gb("verify"), disk_estimate_gb("test")]
    [120, 20, 10]
    >>> [disk_estimate_gb("capture", suites=["a", "b"]), disk_estimate_gb("capture", suites=["all"]), disk_estimate_gb("capture", suites=["s"] * 40)]
    [2, 50, 50]
    >>> [disk_estimate_gb("capture", suites=["a"], shadow_bytes=3 * GB + 1), disk_estimate_gb("capture", suites=["all"], shadow_bytes=GB)]
    [5, 50]
    """
    if kind == "mutate":
        return DISK_NEED_GB["mutate"] * n
    if kind == "capture":
        if "all" in suites or len(suites) >= CAPTURE_ALL_SUITES:
            return CAPTURE_ALL_GB
        return DISK_NEED_GB["capture"] * max(len(suites), 1) + -(-shadow_bytes // GB)
    return DISK_NEED_GB[kind]


def parse_shadow(text):
    """Bytes a worktree capture will hold in its overlay, from `<size> <ext>` lines (one per shared golden of the captured
    suites; a `gz` one is recaptured plain: GZ_RATIO times as big).
    >>> parse_shadow("100 golden\\n10 gz\\nnoise")
    180
    """
    total = 0
    for ln in text.splitlines():
        f = ln.split()
        if len(f) == 2 and f[0].isdigit():
            total += int(f[0]) * (GZ_RATIO if f[1] == "gz" else 1)
    return total


def capture_shadow_bytes(vm, suites):
    """The shared goldens' size of `suites` on the VM (plain, or gz x GZ_RATIO); 0 for a whole-set capture (flat estimate)."""
    if "all" in suites or len(suites) >= CAPTURE_ALL_SUITES:
        return 0
    script = "".join(f'for f in "$HOME/{REPO}/oracle/golden/"{shlex.quote(s)}.golden "$HOME/{REPO}/oracle/golden/"{shlex.quote(s)}.golden.gz; do '
                     '[ -f "$f" ] && echo "$(stat -c %s "$f") ${f##*.}"; done\n' for s in suites)
    _, out, _ = ssh(vm, "bash -s", stdin=script.encode(), check=False)
    return parse_shadow(out.decode())


def parse_df(text):
    """(total, used, free) bytes from the output of `df -B1 [-P] <path>` (the header and a wrapped filesystem name are fine).
    >>> parse_df("Filesystem 1-blocks Used Available Use% Mounted on\\n/dev/sda1 200 150 50 75% /")
    (200, 150, 50)
    >>> parse_df("Filesystem 1-blocks Used Available Use% Mounted on\\n/dev/mapper/very-long-name\\n 200 150 50 75% /")
    (200, 150, 50)
    """
    lines = [ln for ln in text.splitlines() if ln.strip() and not ln.startswith("Filesystem")]
    f = " ".join(lines[-2:] if len(lines) > 1 and len(lines[-1].split()) < 6 else lines[-1:]).split()
    return int(f[1]), int(f[2]), int(f[3])


def pick_deletable(entries, protected=()):
    """The entries ({name, idle (minutes), bytes, in_use}) the guard may offer for deletion, biggest first: target<N> idle
    over 30 min, target-s-agent-* / s-agent-* idle over 30 min (2 h before 2026-11-10), never one a running process uses nor one in `protected` (a
    snapshot whose golden overlay still holds unlanded goldens).
    >>> e = lambda n, i, b, u=False: {"name": n, "idle": i, "bytes": b, "in_use": u}
    >>> [d["name"] for d in pick_deletable([e("target1", 31, 5), e("target2", 29, 9), e("target3", 99, 7, True), e("target0", 60, 12),
    ...                                      e("s-agent-x", 121, 1), e("s-agent-y", 119, 3), e("target-verify", 999, 99)])]
    ['target0', 'target1', 's-agent-y', 's-agent-x']
    >>> [d["name"] for d in pick_deletable([e("s-agent-x", 121, 1), e("s-agent-z", 500, 2)], protected={"s-agent-z"})]
    ['s-agent-x']
    """
    out = []
    for d in entries:
        if d["in_use"] or d["name"] in protected:
            continue
        for rx, minutes in DELETABLE:
            if rx.fullmatch(d["name"]):
                if d["idle"] > minutes:
                    out.append(d)
                break
    return sorted(out, key=lambda d: -d["bytes"])


def parse_listing(text):
    """(free bytes, entries) from LIST_DIRS output: `DF <df line>` and `DIR <name> <idle minutes> <KiB> <in use 0/1>` lines.
    >>> parse_listing("DF /dev/sda1 200 150 50 75% /\\nDIR target1 40 2 0\\nDIR s-agent-a 5 1 1")
    (50, [{'name': 'target1', 'idle': 40, 'bytes': 2048, 'in_use': False}, {'name': 's-agent-a', 'idle': 5, 'bytes': 1024, 'in_use': True}])
    """
    free, entries = None, []
    for ln in text.splitlines():
        f = ln.split()
        if ln.startswith("DF ") and len(f) >= 5:
            free = parse_df("\n".join(["Filesystem", " ".join(f[1:])]))[2]
        elif ln.startswith("DIR ") and len(f) == 5:
            entries.append({"name": f[1], "idle": int(f[2]), "bytes": int(f[3]) * 1024, "in_use": f[4] == "1"})
    return free, entries


def parse_overlays(text):
    """The golden overlays from `OVERLAY <snapshot> <KiB> <files>` lines (see OVERLAY_LOOP), biggest first.
    >>> parse_overlays("OVERLAY s-a 2 3\\nOVERLAY s-b 4096 1\\nDIR x 1 2 0")
    [{'snap': 's-b', 'bytes': 4194304, 'files': 1}, {'snap': 's-a', 'bytes': 2048, 'files': 3}]
    """
    out = []
    for ln in text.splitlines():
        f = ln.split()
        if ln.startswith("OVERLAY ") and len(f) == 4:
            out.append({"snap": f[1], "bytes": int(f[2]) * 1024, "files": int(f[3])})
    return sorted(out, key=lambda o: -o["bytes"])


def format_overlays(overlays):
    """Lines for `status` / the refusal: each overlay's snapshot, size and file count, and the total."""
    if not overlays:
        return ["[remote] golden overlays: none (every capture has been landed)"]
    lines = [f"[remote] golden overlays: {sum(o['bytes'] for o in overlays) / GB:.1f} GB in all in {len(overlays)} snapshot(s) "
             f"(unlanded captures, counted against the disk; land.py promotes them, nothing deletes them):"]
    lines += [f"           {o['bytes'] / GB:6.1f} GB  ~/{REMOTE_WT}/{o['snap']}/oracle/golden-overlay  ({o['files']} files)" for o in overlays]
    return lines


def format_refusal(vm, what, need_gb, free, deletable, overlays=()):
    """The message when a job is refused for lack of disk: free vs needed, the deletable dirs, the override flag."""
    lines = [f"[remote] {vm}: only {free / GB:.1f} GB free, {what} needs about {need_gb} GB. Not starting (--force-disk overrides)."]
    if deletable:
        lines.append(f"[remote] deletable in ~/{REMOTE_WT} (idle, not used by a running process; {sum(d['bytes'] for d in deletable) / GB:.1f} GB in all):")
        lines += [f"           {d['bytes'] / GB:6.1f} GB  {d['name']}  (idle {d['idle']} min)" for d in deletable]
        lines.append(f"[remote] delete with: cd ~/{REMOTE_WT} && rm -rf {' '.join(d['name'] for d in deletable[:3])}  (on {vm}; remote.py clean-merged --vm {vm} sweeps merged agents' dirs)")
    else:
        lines.append(f"[remote] no idle target / agent snapshot dir to delete in ~/{REMOTE_WT}; look at `remote.py status --vm {vm}`.")
    if overlays:
        lines += format_overlays(overlays)
    return "\n".join(lines)


# one remote snippet: in_use NAME is true when a running process has ~/mcwt/NAME in its command line, cwd or CARGO_TARGET_DIR
# (fed to `bash -s` on stdin so the ssh command line itself never names a dir)
IN_USE_SH = r"""
procs=$(for p in /proc/[0-9]*; do tr '\0' ' ' 2>/dev/null < $p/cmdline; echo; readlink $p/cwd 2>/dev/null; tr '\0' '\n' 2>/dev/null < $p/environ | grep '^CARGO_TARGET_DIR='; done)
in_use() { printf '%s\n' "$procs" | grep -Eq "mcwt/$1([^A-Za-z0-9_.-]|$)"; }
"""
# the golden overlays of the snapshots (real dirs only: a verify snapshot's is a symlink to the working copy's): one
# `OVERLAY <snapshot> <KiB> <files>` line each (run in ~/mcwt)
OVERLAY_LOOP = r"""
for o in s-*/oracle/golden-overlay; do
  [ -d "$o" ] && [ ! -L "$o" ] || continue
  kb=$(nice -n 19 du -sk "$o" 2>/dev/null | cut -f1); n=$(nice -n 19 find "$o" -type f 2>/dev/null | wc -l)
  echo "OVERLAY ${o%%/*} ${kb:-0} $n"
done
"""
OVERLAYS_SH = 'cd "$HOME/mcwt" 2>/dev/null || exit 0\n' + OVERLAY_LOOP
LIST_DIRS = IN_USE_SH + r"""
df -B1 -P "$HOME" | tail -1 | sed 's/^/DF /'
now=$(date +%s)
cd "$HOME/mcwt" 2>/dev/null || exit 0
for d in target[0-9]* *s-agent-*; do
  [ -d "$d" ] && [ ! -L "$d" ] || continue
  newest=$(nice -n 19 find "$d" -maxdepth 2 -printf '%T@\n' 2>/dev/null | sort -n | tail -1); newest=${newest%.*}
  kb=$(nice -n 19 du -sk "$d" 2>/dev/null | cut -f1)
  if in_use "$d"; then u=1; else u=0; fi
  echo "DIR $d $(( (now - ${newest:-0}) / 60 )) ${kb:-0} $u"
done
""" + OVERLAY_LOOP


def free_bytes(vm):
    _, out, _ = ssh(vm, "df -B1 -P ~")
    return parse_df(out.decode())[2]


def disk_line(vm):
    """One prominent line: free GB of the VM's disk."""
    total, used, free = parse_df(ssh(vm, "df -B1 -P ~")[1].decode())
    low = f"  ** LOW: under {LOW_FREE_GB} GB **" if free < LOW_FREE_GB * GB else ""
    return f"[remote] {vm} FREE DISK: {free / GB:.1f} GB of {total / GB:.0f} GB ({100 * used // max(total, 1)}% used){low}"


def disk_guard(vm, need_gb, what, force=False):
    """Refuses (SystemExit) when the VM has less free disk than the job's estimate, listing what can be deleted."""
    free = free_bytes(vm)
    if free < GC_TRIGGER_GB * GB:
        free = gc_agent_dirs(vm, free)
    if free >= need_gb * GB:
        print(f"[remote] {vm}: {free / GB:.1f} GB free, {what} needs about {need_gb} GB", flush=True)
        return
    if force:
        print(f"[remote] {vm}: only {free / GB:.1f} GB free, {what} needs about {need_gb} GB; going on (--force-disk)", flush=True)
        return
    _, out, _ = ssh(vm, "bash -s", stdin=LIST_DIRS.encode(), check=False)
    free2, entries = parse_listing(out.decode())
    overlays = parse_overlays(out.decode())
    raise NoRoom(format_refusal(vm, what, need_gb, free if free2 is None else free2,
                                    pick_deletable(entries, {o["snap"] for o in overlays}), overlays))


# ---------------------------------------------------------------- --vm auto: the job goes where the room is (test, clippy)
def parse_probe(text):
    """(goldens, total, used, free) from PROBE_SH's output: the `GOLDENS <n>` line and the `df -B1 -P` line (the `DIR` lines
    are parse_dirs'). >>> parse_probe("GOLDENS 544\\n/dev/root 290 246 45 85% /")
    (544, 290, 246, 45)
    >>> parse_probe("GOLDENS 0\\nFilesystem 1-blocks Used Available Use% Mounted on\\n/dev/sda1 200 150 50 75% /\\nDIR 12 target-s-x")
    (0, 200, 150, 50)
    """
    goldens, rest = 0, []
    for ln in text.splitlines():
        if ln.startswith("GOLDENS "):
            tail = ln[len("GOLDENS "):].strip()
            goldens = int(tail) if tail.isdigit() else 0
        elif not ln.startswith("DIR "):
            rest.append(ln)
    return (goldens, *parse_df("\n".join(rest)))


def parse_dirs(text):
    """{target dir: bytes} from the `DIR <KiB> <name>` lines of PROBE_SH's output (du of each target-* dir under ~/mcwt).
    >>> parse_dirs("GOLDENS 1\\nDIR 2 target-s-x\\nDIR 3 target-clippy\\nDIR x junk")
    {'target-s-x': 2048, 'target-clippy': 3072}
    """
    out = {}
    for ln in text.splitlines():
        parts = ln.split()
        if len(parts) == 3 and parts[0] == "DIR" and parts[1].isdigit():
            out[parts[2]] = int(parts[1]) * 1024
    return out


def vm_slots(vm):
    """Heavy slots of a VM (its VMS row; MCR_HEAVY_SLOTS of its test jobs). >>> [vm_slots("gcp"), vm_slots("oracle"), vm_slots("nope")]
    [2, 1, 2]"""
    return int(VMS.get(vm, {}).get("slots", DEFAULT_SLOTS))


def vm_jobs(vm):
    """CARGO_BUILD_JOBS of a job on a VM (its VMS row). >>> [vm_jobs("gcp"), vm_jobs("oracle"), vm_jobs("nope")]
    [8, 16, 8]"""
    return int(VMS.get(vm, {}).get("jobs", DEFAULT_JOBS))


AUTO_TIER = {"civo": 0, "ovh": 0, "oracle": 2, "akamai": 3}  # overflow order of `--vm auto` (2026-11-23; ovh joined tier 0 on 2026-11-27: civo ran at load ~31 on 16 vCPU while ovh had room): a VM of a higher tier is only picked when
# every qualifying VM of the lower tiers has its heavy slot taken (queue_pressure >= 1). A VM not named here is tier 0.


def vm_tier(vm):
    """Overflow tier of a VM for `--vm auto` (0 = preferred). >>> [vm_tier("civo"), vm_tier("ovh"), vm_tier("oracle"), vm_tier("akamai"), vm_tier("gcp")]
    [0, 0, 2, 3, 0]"""
    return AUTO_TIER.get(vm, 0)


def vm_small(vm):
    """A small VM (4 vCPU class; its VMS row "small"): light jobs prefer it, heavy jobs go there only as a last resort.
    >>> [vm_small("akamai"), vm_small("ovh"), vm_small("civo"), vm_small("nope")]
    [True, False, False, False]"""
    return bool(VMS.get(vm, {}).get("small", False))


# Job size classes of `--vm auto` (2026-11-23). LIGHT: a test / clippy of 1-2 crates none of which is a big one (BIG_CRATES), or a
# `-k`-filtered test (only light on a VM whose target for this agent is warm: "light_warm"). HEAVY: everything else (workspace
# test / clippy, the client, cross builds, captures, gates). Python-only / docs-only parts of a preland never reach this code.
BIG_CRATES = frozenset({"client", "mc-client", "render-vk", "render-gl"})
HEAVY, LIGHT, LIGHT_WARM = "heavy", "light", "light_warm"


def job_size(packages, k_filters=()):
    """HEAVY / LIGHT / LIGHT_WARM of a test or clippy job from its `-p` crates and its `-k` filters.
    >>> [job_size([]), job_size(["mc-settings"]), job_size(["mc-core", "mc-server"]), job_size(["mc-core", "mc-server", "mc-net"])]
    ['heavy', 'light', 'light', 'heavy']
    >>> [job_size(["client"]), job_size(["mc-core", "render-vk"]), job_size([], ["oracle_x"]), job_size(["client"], ["x"])]
    ['heavy', 'heavy', 'light_warm', 'heavy']
    """
    pk = [x for x in packages if x]
    if pk:
        return LIGHT if len(pk) <= 2 and not BIG_CRATES.intersection(pk) else HEAVY
    return LIGHT_WARM if k_filters else HEAVY


def test_size(args):
    """job_size of a `remote.py test` job from its testpar args (`-p X`, `-k Y`).
    >>> [test_size(["--profile", "release", "-p", "mc-settings"]), test_size(["-k", "a", "-k", "b"]), test_size(["--profile", "release"])]
    ['light', 'light_warm', 'heavy']
    """
    pk, kf = [], []
    for i, x in enumerate(args):
        nxt = args[i + 1] if i + 1 < len(args) else None
        if x == "-p" and nxt:
            pk.append(nxt)
        elif x == "-k" and nxt:
            kf.append(nxt)
    return job_size(pk, kf)


def vm_weight(vm):
    """How many times slower than civo a VM is (its VMS row "weight", default 1): its queue counts that many times in the ranking
    when every VM is busy. >>> [vm_weight("civo"), vm_weight("akamai"), vm_weight("nope")]
    [1, 4, 1]"""
    return int(VMS.get(vm, {}).get("weight", 1))


def vm_floor_gb(vm):
    """GB a VM keeps free after every admitted job reached its full size (its VMS row "floor_gb"; a VM without one: 0).
    >>> [vm_floor_gb("gcp"), vm_floor_gb("oracle"), vm_floor_gb("nope")]
    [40, 25, 0]"""
    return int(VMS.get(vm, {}).get("floor_gb", 0))


def parse_load(text):
    """{"load" (1-minute average), "cores", "tp" (testpar jobs running or waiting)} from PROBE_SH's `LOAD <load> <cores> <n>`
    line; {} when it is missing or garbled (an old probe cache, a VM that did not print it).
    >>> parse_load("GOLDENS 1\\nLOAD 66.5 16 24\\n")
    {'load': 66.5, 'cores': 16, 'tp': 24}
    >>> [parse_load("GOLDENS 1"), parse_load("LOAD x 16 2"), parse_load("LOAD 1.0 16")]
    [{}, {}, {}]
    """
    for ln in text.splitlines():
        parts = ln.split()
        if len(parts) == 4 and parts[0] == "LOAD":
            try:
                return {"load": float(parts[1]), "cores": max(1, int(parts[2])), "tp": max(0, int(parts[3]))}
            except ValueError:
                return {}
    return {}


def new_target_gb(kind, dirs=None):
    """GB a NEW `kind` target dir books on a VM whose target dir sizes are `dirs`. A test dir: TARGET_MEASURE_FACTOR x the biggest
    live agent build dir there (`target-s-agent-*`, not the clippy ones), at least MIN_TEST_TARGET_GB; with none to measure the
    NEW_TARGET_GB constant (the cold estimate). It falls by itself when the dirs shrink (debug 0, merged test binaries). Clippy: constant.
    >>> [new_target_gb("test"), new_target_gb("test", {}), new_target_gb("clippy", {"target-s-agent-a": 50 * GB})]
    [70, 70, 7]
    >>> [new_target_gb("test", {"target-s-agent-a": 10 * GB, "target-s-agent-a-clippy": 40 * GB, "target-verify": 90 * GB}),
    ...  new_target_gb("test", {"target-s-agent-a": 20 * GB, "target-s-agent-b": 30 * GB}), new_target_gb("test", {"target-s-agent-a": GB})]
    [15, 39, 15]
    """
    const = NEW_TARGET_GB.get(kind, NEW_TARGET_GB["test"])
    if kind == "clippy":
        return const
    sizes = [b for d, b in (dirs or {}).items() if d.startswith("target-s-agent-") and "-clippy" not in d]
    if not sizes:
        return const
    return max(MIN_TEST_TARGET_GB, int(max(sizes) * TARGET_MEASURE_FACTOR / GB + 0.999))


def _backoff(n, cap=2.0):
    """Seconds to sleep before retry number `n`: 0.1 s growing 1.5x to `cap`, times a random 0.5-1.5 (jitter, so 25 waiting jobs
    do not poll in step).
    >>> all(0.05 <= _backoff(0) <= 0.15 for _ in range(20)), all(_backoff(50) <= 3.0 for _ in range(20))
    (True, True)
    """
    return min(cap, 0.1 * 1.5 ** min(n, 60)) * random.uniform(0.5, 1.5)  # min(n, 60): 1.5 ** n overflows a float near n = 1750 (a lock wait of an hour died of it, 2026-11-21)


def load_cache():
    """The probe file: {"probes": {vm: {"t", "free", "total", "goldens", "dirs"}}, "reserve": [booking]}; {} when absent.
    A torn file (a writer mid-copy) or a read refused while another job replaces it (Windows PermissionError) is re-read with
    backoff for up to CACHE_READ_RETRY_S before the file counts as unusable ({}): returning {} at once made the caller save a
    cache without the bookings it could not see."""
    t0 = time.time()
    n = 0
    while True:
        try:
            d = json.loads(PROBE_FILE.read_text(encoding="utf-8"))
            return d if isinstance(d, dict) else {}
        except FileNotFoundError:
            return {}
        except (OSError, ValueError):
            if time.time() - t0 > CACHE_READ_RETRY_S:
                return {}
            time.sleep(_backoff(n, 0.5))
            n += 1


def save_cache(cache):
    """Writes the probe file atomically (tmp + replace). A replace refused because another job is reading the file (Windows
    PermissionError) is retried with backoff for up to CACHE_WRITE_RETRY_S; after that the write is dropped (a cache)."""
    t0 = time.time()
    n = 0
    while True:
        try:
            PROBE_FILE.parent.mkdir(parents=True, exist_ok=True)
            tmp = PROBE_FILE.with_name(f"{PROBE_FILE.name}.{os.getpid()}.{threading.get_ident()}.tmp")
            tmp.write_text(json.dumps(cache), encoding="utf-8")
            os.replace(tmp, PROBE_FILE)
            return
        except OSError:
            if time.time() - t0 > CACHE_WRITE_RETRY_S:
                return  # a cache: losing it only costs a probe
            time.sleep(_backoff(n, 0.5))
            n += 1


def fresh(entry, now, ttl):
    """True when a cache entry is younger than `ttl` seconds.
    >>> fresh({"t": 100}, 130, 60), fresh({"t": 100}, 161, 60), fresh(None, 0, 60)
    (True, False, False)
    """
    return isinstance(entry, dict) and now - entry.get("t", 0) < ttl


def _lock_holder_pid(path):
    try:
        return int(path.read_text(encoding="utf-8").split()[0])
    except (OSError, ValueError, IndexError):
        return None  # empty (the holder is between create and write) or unreadable: only the age decides


def _lock_stale(path):
    """A lock is stale when it is older than LOCK_STALE_S (it is held for milliseconds) or its holder's pid is dead."""
    try:
        if time.time() - path.stat().st_mtime > LOCK_STALE_S:
            return True
    except OSError:
        return False
    pid = _lock_holder_pid(path)
    return pid is not None and pid != os.getpid() and not worktree.pid_alive(pid)


def _take_over_stale(path):
    """Removes a stale lock without deleting a live one that another waiter took over a moment before us: the stale file is first
    renamed to a name of our own (one waiter wins the rename), and a renamed file that turns out live is put back."""
    mine = path.with_name(f"{path.name}.stale.{os.getpid()}.{random.randrange(1 << 30)}")
    try:
        os.replace(path, mine)
    except OSError:
        return  # someone else took it over (or released it) first
    if not _lock_stale(mine):  # we grabbed a live lock: give it back unless a third job has already created a new one
        try:
            os.link(mine, path)
        except OSError:
            pass
    with contextlib.suppress(OSError):
        mine.unlink()


@contextlib.contextmanager
def cache_lock(wait_s=None):
    """Holds `<probe file>.lock` (created O_EXCL, holding "<pid> <time> <token>") around a short read-modify-write of the probe
    file; never around an ssh. Yields True when held. A lock whose holder is dead or which is older than LOCK_STALE_S is broken.
    After `wait_s` (default LOCK_WAIT_S) without getting it, yields False instead of failing: the caller goes on with what it
    has (the cache is only a cache), so lock contention can never fail a job (2026-11-12, 11-21, 11-22)."""
    wait_s = LOCK_WAIT_S if wait_s is None else wait_s
    path = PROBE_FILE.with_name(PROBE_FILE.name + ".lock")
    token = f"{os.getpid()} {time.time():.0f} {threading.get_ident()}.{random.randrange(1 << 30)}"
    got = False
    try:
        path.parent.mkdir(parents=True, exist_ok=True)
        t0 = time.time()
        n = 0
        while True:
            try:
                fd = os.open(str(path), os.O_CREAT | os.O_EXCL | os.O_WRONLY)
                try:
                    os.write(fd, token.encode())
                finally:
                    os.close(fd)
                got = True
                break
            except FileExistsError:
                if _lock_stale(path):
                    _take_over_stale(path)
                    continue
            except PermissionError:
                pass  # Windows: the file is being deleted by its holder right now; retry
            if time.time() - t0 > wait_s:
                break
            time.sleep(_backoff(n))
            n += 1
    except OSError:
        pass  # an unusable lock dir: go on without
    try:
        yield got
    finally:
        if got:
            with contextlib.suppress(OSError):
                if path.read_text(encoding="utf-8") == token:  # not a lock that a waiter broke and another job now holds
                    path.unlink()


def update_cache(fn):
    """fn(cache) then save, under a short lock; True when written. When the lock stays busy the update is skipped: the callers
    only write probes (a cache), never bookings."""
    with cache_lock(LOCK_WRITE_WAIT_S) as got:
        if not got:
            return False
        cache = load_cache()
        fn(cache)
        save_cache(cache)
        return True


def target_dirs(name, kind):
    """The target dirs (under ~/mcwt) a `kind` job of checkout `name` builds: test -> target-<name>; clippy -> its two lint dirs.
    >>> target_dirs("s-x", "test"), target_dirs("s-x", "clippy")
    (['target-s-x'], ['target-s-x-clippy', 'target-s-x-clippy-perf'])
    """
    if kind == "clippy":
        return [f"target-{name}-clippy", f"target-{name}-clippy-perf"]
    return [f"target-{name}"]


def target_present(dirs, name):
    """True when this checkout's agent target dir (target-<name>, or a target-<name>-* build dir) is among the VM's `dirs`.
    >>> target_present({"target-s-a-clippy": 5, "target-s-ab": 1}, "s-a"), target_present({"target-s-ab": 1}, "s-a")
    (True, False)
    """
    return any(d == f"target-{name}" or d.startswith(f"target-{name}-") for d in dirs)


def booking_left(b, dirs, now):
    """Bytes a booking still holds back on its VM: its estimate less what its target dirs already hold (df counts those, so the
    room shrinks as the build fills in), 0 once they hold it. While its dirs are not there, it lapses after RESERVE_TTL_S.
    >>> b = {"t": 1000, "gb": 32, "dirs": ["target-s-a"]}
    >>> booking_left(b, {}, 1100) // GB, booking_left(b, {}, 1700), booking_left(b, {"target-s-a": 20 * GB}, 1700) // GB, booking_left(b, {"target-s-a": 40 * GB}, 1700)
    (32, 0, 12, 0)
    """
    held = sum((dirs or {}).get(d, 0) for d in b.get("dirs") or [])
    if held <= 0:
        return 0 if now - b.get("t", 0) >= RESERVE_TTL_S else int(b.get("gb", 0)) * GB
    return max(0, int(b.get("gb", 0)) * GB - held)


def reserved_bytes(reserves, vm, now, dirs=None):
    """Bytes still booked on `vm` (booking_left of each of its bookings; `dirs` = the VM's target dir sizes from probe_vm).
    >>> r = [{"vm": "aws", "t": 900, "gb": 30, "dirs": []}, {"vm": "aws", "t": 500, "gb": 5, "dirs": []}, {"vm": "oracle", "t": 900, "gb": 9, "dirs": []}]
    >>> reserved_bytes(r, "aws", 1000) // GB
    35
    """
    return sum(booking_left(r, dirs, now) for r in reserves if isinstance(r, dict) and r.get("vm") == vm)


def live_reserves(reserves, dirs_by_vm, now):
    """The bookings that still hold room. A booking on a VM whose dirs were not probed is judged by its age alone.
    >>> live_reserves([{"vm": "aws", "t": 0, "gb": 32, "dirs": ["target-s-a"]}, {"vm": "oracle", "t": 990, "gb": 7, "dirs": []}],
    ...               {"aws": {"target-s-a": 32 * GB}}, 1000)
    [{'vm': 'oracle', 't': 990, 'gb': 7, 'dirs': []}]
    """
    return [r for r in reserves if isinstance(r, dict) and booking_left(r, dirs_by_vm.get(r.get("vm")), now) > 0]


def new_booking(vm, name, kind, now, dirs=None):
    """The booking a job that starts `kind` target dirs of checkout `name` on `vm` leaves in the probe file (`dirs` = that VM's
    target dir sizes: new_target_gb measures the booking from them)."""
    return {"vm": vm, "t": now, "key": f"{name}:{kind}", "gb": new_target_gb(kind, dirs), "dirs": target_dirs(name, kind)}


def new_target_need(kind, gb=None):
    """Bytes a NEW `kind` target dir needs free after the other bookings: its booking (`gb`, measured by new_target_gb; the
    constant without) and the headroom.
    >>> new_target_need("test") // GB, new_target_need("clippy") // GB, new_target_need("test", 20) // GB
    (75, 12, 25)
    """
    return ((new_target_gb(kind) if gb is None else gb) + NEW_TARGET_HEADROOM_GB) * GB


def queue_pressure(vm, p):
    """Jobs per heavy slot on a VM: the testpar jobs the probe saw (running + waiting: `jobs`) plus the jobs this PC booked since
    (`pending`), over its slots. 0 for a probe that carries neither (old cache, tests).
    >>> [queue_pressure("gcp", {"jobs": 24, "pending": 2}), queue_pressure("oracle", {"jobs": 1}), queue_pressure("gcp", {})]
    [13.0, 1.0, 0.0]
    """
    return (p.get("jobs", 0) + p.get("pending", 0)) / vm_slots(vm)


def vm_rank(vm, p):
    """Sort key of a VM for `--vm auto`, smallest first: jobs per slot, then the 1-minute load per core, then (last, a
    tie-break only: disk is a gate) the most free space."""
    return (queue_pressure(vm, p) * vm_weight(vm), p.get("load", 0.0) / max(1, p.get("cores", 1)), -p["free"])


def allowed_vms(ok, probes, size=HEAVY):
    """The VMs of `ok` a job of `size` may use: every big VM; a small VM when the job is light there (LIGHT, or LIGHT_WARM with this
    agent's target dir warm on it), or, for a heavy job, only when no big VM of `ok` has a free heavy slot and the small VM's target
    dir is warm (a cold 4-vCPU build is the slowest place to wait).
    >>> f = lambda jobs, target=False: {"free": 100 * GB, "goldens": 1, "target": target, "jobs": jobs}
    >>> ok = ["civo", "oracle", "akamai"]
    >>> allowed_vms(ok, {"civo": f(0), "oracle": f(0), "akamai": f(0, True)})
    ['civo', 'oracle']
    >>> allowed_vms(ok, {"civo": f(1), "oracle": f(1), "akamai": f(0, True)})
    ['civo', 'oracle', 'akamai']
    >>> allowed_vms(ok, {"civo": f(1), "oracle": f(1), "akamai": f(0)})
    ['civo', 'oracle']
    >>> allowed_vms(ok, {"civo": f(0), "oracle": f(0), "akamai": f(0)}, LIGHT)
    ['civo', 'oracle', 'akamai']
    >>> allowed_vms(ok, {"civo": f(0), "oracle": f(0), "akamai": f(0)}, LIGHT_WARM)
    ['civo', 'oracle']
    """
    big_free = any(queue_pressure(v, probes[v]) < 1 for v in ok if not vm_small(v))
    out = []
    for v in ok:
        if not vm_small(v):
            out.append(v)
        elif size == LIGHT or (size == LIGHT_WARM and probes[v]["target"]):
            out.append(v)
        elif probes[v]["target"] and not big_free:
            out.append(v)
    return out


def light_here(vm, probes, size):
    """True when a job of `size` counts as light on `vm` (a small VM is preferred then)."""
    return vm_small(vm) and (size == LIGHT or (size == LIGHT_WARM and probes[vm]["target"]))


def overflow_pool(ok, probes, size=HEAVY):
    """The VMs `--vm auto` ranks among `ok` (allowed_vms of the job's size): those of the best (group, AUTO_TIER) that has a VM with a
    free heavy slot (queue_pressure < 1), where group 0 = a small VM the job is light on (a free small VM first), group 1 = the rest:
    civo, then oracle, then a small VM a heavy job may use. When no VM has a free slot, all of them (the ranking then counts each
    queue by the VM's weight).
    >>> f = lambda jobs: {"free": 100 * GB, "goldens": 1, "target": False, "jobs": jobs}
    >>> overflow_pool(["civo", "oracle", "akamai"], {"civo": f(1), "oracle": f(0), "akamai": f(0)})
    ['oracle']
    >>> overflow_pool(["civo", "oracle", "akamai"], {"civo": f(0), "oracle": f(0), "akamai": f(0)})
    ['civo']
    >>> overflow_pool(["civo", "oracle", "akamai"], {"civo": f(0), "oracle": f(0), "akamai": f(0)}, LIGHT)
    ['akamai']
    >>> overflow_pool(["civo", "oracle", "akamai"], {"civo": f(0), "oracle": f(0), "akamai": f(1)}, LIGHT)
    ['civo']
    >>> overflow_pool(["civo", "oracle"], {"civo": f(2), "oracle": f(2)})
    ['civo', 'oracle']
    """
    ok = allowed_vms(ok, probes, size)
    free = [v for v in ok if queue_pressure(v, probes[v]) < 1]
    if not free:
        return list(ok)
    key = lambda v: (0 if light_here(v, probes, size) else 1, vm_tier(v))
    t = min(key(v) for v in free)
    return [v for v in free if key(v) == t]


def choose_vm(probes, need_gb, needs_goldens, force=False, candidates=None, kind="test", goldens_vms=None, size=HEAVY, last_vm=None):
    """(vm or None, reason, notes) for `--vm auto`. `probes` maps a VM to {"free" (bytes, bookings already taken off), "raw"
    (optional: free without the bookings; a job reusing its existing target dir is checked against this, since the bookings
    are for new target dirs), "goldens" (entries in its golden dir, for the notes), "target" (this checkout's target dir is
    there, or its own booking is on that VM)}, or to None when the VM does not answer. A VM is out when the job needs the
    goldens and is not in GOLDENS_VMS, when it has less free than the job needs, or when a NEW `kind` target dir would not
    fit (new_target_need; "new_gb" = its measured booking there). Among the rest: for a job that reads no golden file, a VM that
    lacks the goldens (the golden VMs keep the room for the golden jobs); else the least loaded (vm_rank: queued jobs per slot,
    then load per core; "jobs" / "pending" / "load" / "cores" of the probe, none = idle), where the VM holding this checkout's
    target dir wins unless its heavy slot is busy while the best VM's is free (a warm dir is worth waiting for only while the
    slot is free; `size` and `last_vm`: allowed_vms, overflow_pool). `force` (--force-disk) skips the free-space floors, not the goldens.
    >>> both = {"candidates": ("aws", "oracle"), "goldens_vms": ("aws",)}  # two VMs named here (the production lists hold azure and oracle, both with the goldens)
    >>> pr = {"aws": {"free": 100 * GB, "goldens": 544, "target": False}, "oracle": {"free": 150 * GB, "goldens": 20, "target": False}}
    >>> [choose_vm(pr, 10, False, **both)[0], choose_vm(pr, 10, True, **both)[0]]
    ['oracle', 'aws']
    >>> choose_vm(dict(pr, aws={"free": 100 * GB, "goldens": 544, "target": True}), 10, False, **both)[0]
    'aws'
    >>> choose_vm({"aws": None, "oracle": {"free": 20 * GB, "goldens": 0, "target": False}}, 10, False, **both)[0] is None
    True
    >>> choose_vm({"aws": {"free": 4 * GB, "raw": 63 * GB, "goldens": 544, "target": True}, "oracle": None}, 10, True, **both)[0]
    'aws'
    >>> choose_vm({"aws": {"free": 4 * GB, "raw": 63 * GB, "goldens": 544, "target": False}, "oracle": None}, 10, True, **both)[0] is None
    True
    >>> go = {"candidates": ("gcp", "oracle"), "goldens_vms": ("gcp", "oracle")}  # gcp is still named here: a draining VM is out of GOLDENS_VMS
    >>> choose_vm({"gcp": {"free": 400 * GB, "goldens": 640, "target": False}, "oracle": {"free": 100 * GB, "goldens": 544, "target": False}}, 10, False, **go)[0]  # gcp + oracle named here (the production list changes)
    'gcp'
    >>> choose_vm({"gcp": None, "oracle": {"free": 100 * GB, "goldens": 544, "target": False}}, 10, True, **go)[0]  # GCP down: Oracle
    'oracle'
    >>> busy = {"gcp": {"free": 400 * GB, "goldens": 640, "target": False, "jobs": 24, "load": 66.0},
    ...         "oracle": {"free": 100 * GB, "goldens": 544, "target": False, "jobs": 0, "load": 0.3}}
    >>> choose_vm(busy, 10, True, **go)[0]  # the loaded gcp has the room, the idle oracle gets the job
    'oracle'
    >>> choose_vm(dict(busy, gcp=dict(busy["gcp"], target=True)), 10, True, **go)[0]  # its dir is on gcp, whose slot is busy while oracle's is free: move
    'oracle'
    >>> choose_vm(dict(busy, gcp=dict(busy["gcp"], target=True, jobs=3), oracle=dict(busy["oracle"], jobs=1)), 10, True, **go)[0]  # both slots busy: stay
    'gcp'
    >>> choose_vm(dict(busy, gcp=dict(busy["gcp"], jobs=0, load=0.1), oracle=dict(busy["oracle"], new_gb=200)), 10, True, **go)[0]  # the disk gate
    'gcp'
    """
    candidates = AUTO_VMS if candidates is None else candidates  # read when called: tests name their own lists
    goldens_vms = GOLDENS_VMS if goldens_vms is None else goldens_vms
    notes, ok = [], []
    for vm in candidates:
        p = probes.get(vm)
        if p is None:
            notes.append(f"{vm}: does not answer")
            continue
        desc = (f"{vm}: {p['free'] / GB:.1f} GB free, {p['goldens']} golden entries, "
                f"target dir {'here' if p['target'] else 'not here'}")
        if needs_goldens and vm not in goldens_vms:
            notes.append(f"{desc} (out: the job needs the goldens, which this VM lacks)")
        elif (p.get("raw", p["free"]) if p["target"] else p["free"]) < need_gb * GB and not force:
            notes.append(f"{desc} (out: the job needs about {need_gb} GB)")
        elif not p["target"] and p["free"] < new_target_need(kind, p.get("new_gb")) and not force:
            notes.append(f"{desc} (out: a new {kind} target dir needs {new_target_need(kind, p.get('new_gb')) / GB:.0f} GB)")
        else:
            ok.append(vm)
            notes.append(f"{desc}, {queue_pressure(vm, p):.1f} jobs/slot, load {p.get('load', 0.0):.1f}/{p.get('cores', '?')} (ok)")
    if not ok:
        return None, "no VM qualifies", notes
    allowed = allowed_vms(ok, probes, size)
    if not allowed:
        notes.append("only a small VM qualifies, and a heavy job goes there only with a warm target dir while the big VMs are full")
        return None, "no VM qualifies", notes
    pool = overflow_pool(ok, probes, size)
    best = min(pool, key=lambda v: (vm_rank(v, probes[v]), v != last_vm))  # a tie goes to the VM this agent used last
    held = [v for v in allowed if probes[v]["target"]]
    if held:  # affinity: the jobs of an agent stay where its target dir is warm, unless that VM's slot is busy and another has a free one
        h = min(held, key=lambda v: vm_rank(v, probes[v]))
        if queue_pressure(h, probes[h]) < 1 or queue_pressure(best, probes[best]) >= 1:
            return h, "holds this checkout's target dir", notes
        notes.append(f"{h} holds this checkout's target dir, but its heavy slot is busy and {best} has a free one: moving")
    if not needs_goldens:
        plain = [v for v in allowed if v not in goldens_vms]
        if plain:
            return plain[0], "a job that reads no golden file goes to a VM without the goldens first", notes
    ranks = {vm_rank(v, probes[v])[:2] for v in ok}
    return best, ("least loaded" if len(ranks) > 1 else "most free space"), notes


def new_target_verdict(free_eff, present, kind="test", force=False, gb=None):
    """(ok, text) for a job on a VM with `free_eff` bytes free after the bookings: an existing target dir (or this checkout's own
    booking) is always fine; a new one needs new_target_need(kind). `force` (--force-disk) lets it through, and the text says so.
    >>> [new_target_verdict(10 * GB, True)[0], new_target_verdict(10 * GB, False)[0], new_target_verdict(80 * GB, False)[0],
    ...  new_target_verdict(10 * GB, False, "test", True)[0], new_target_verdict(12 * GB, False, "clippy")[0]]
    [True, False, True, True, True]
    """
    need = new_target_need(kind, gb)
    if present or free_eff >= need:
        return True, ""
    return force, (f"only {free_eff / GB:.1f} GB free after bookings; a new {kind} target dir needs {need / GB:.0f} GB "
                   f"(--force-disk overrides)")


def stale_probe(vm, now, max_age=PROBE_STALE_S):
    """The last known probe of `vm` (any age under `max_age`), marked "stale": True, or None: what a job uses when the probe ssh is slow
    or fails (a busy VM must not fail admission; the values only gate and rank, the job's own ssh fails loudly if the VM is gone)."""
    cache = load_cache()
    probes = cache.get("probes") if isinstance(cache.get("probes"), dict) else {}
    e = probes.get(vm)
    if not isinstance(e, dict) or not all(k in e for k in ("t", "free", "total", "goldens")) or now - e["t"] >= max_age:
        return None
    return {"free": e["free"], "total": e["total"], "goldens": e["goldens"], "dirs": e.get("dirs") or {}, "probe_t": e["t"], "stale": True,
            **{k: e[k] for k in ("load", "cores", "tp") if k in e}}


def probe_vm(vm, now):
    """{"free", "total", "goldens", "dirs" ({target dir: bytes}), "probe_t", and "load" / "cores" / "tp" when the probe has them} of a VM: the probe file's entry when under PROBE_TTL_S old (read without any lock: the file is replaced atomically), else
    one short ssh (cheap commands only: PROBE_SH; written back under a brief lock, skipped when that is busy). When the ssh fails or
    times out, the last known values (stale_probe, "stale": True) stand in; None when the VM does not answer and none is known."""
    cache = load_cache()
    probes = cache.get("probes") if isinstance(cache.get("probes"), dict) else {}
    e = probes.get(vm)
    if not fresh(e, now, PROBE_TTL_S):
        rc, out, _ = ssh(vm, "bash -s", stdin=PROBE_SH.encode(), check=False, retries=2, timeout=PROBE_SSH_TIMEOUT_S,
                         connect_timeout=PROBE_CONNECT_S)
        if rc != 0:
            return stale_probe(vm, now)
        text = out.decode(errors="replace")
        try:
            goldens, total, _used, free = parse_probe(text)
        except (ValueError, IndexError):
            return stale_probe(vm, now)
        e = {"t": now, "free": free, "total": total, "goldens": goldens, "dirs": parse_dirs(text), **parse_load(text)}

        def put(c, vm=vm, e=e):
            if not isinstance(c.get("probes"), dict):
                c["probes"] = {}
            c["probes"][vm] = e

        update_cache(put)
    return {"free": e["free"], "total": e["total"], "goldens": e["goldens"], "dirs": e.get("dirs") or {}, "probe_t": e["t"],
            **{k: e[k] for k in ("load", "cores", "tp") if k in e}}


def probe_all(vms, now, wait_s=None):
    """{vm: probe_vm(vm, now)} with the VMs probed in parallel; a VM that has not answered after `wait_s` (default PROBE_ALL_S)
    or whose probe raised something other than SystemExit counts as its last known probe (stale_probe) or None, so one dead or hung VM
    cannot stall the others."""
    wait_s = PROBE_ALL_S if wait_s is None else wait_s
    vms = list(vms)
    if len(vms) == 1:
        return {vms[0]: probe_vm(vms[0], now)}
    out = {v: None for v in vms}
    errs = []

    def run(v):
        try:
            out[v] = probe_vm(v, now)
        except SystemExit as e:  # a retired VM name etc.: as when probed inline
            errs.append(e)
        except Exception:  # noqa: BLE001
            out[v] = stale_probe(v, time.time())

    ths = [threading.Thread(target=run, args=(v,), daemon=True) for v in vms]
    for t in ths:
        t.start()
    end = time.time() + wait_s
    for t in ths:
        t.join(max(0.0, end - time.time()))
    for v, t in zip(vms, ths):
        if t.is_alive() and out[v] is None:  # a probe still hanging at the deadline: the last known values, not a failed job
            try:
                out[v] = stale_probe(v, now)
            except Exception:  # noqa: BLE001
                pass
    if errs and all(v is None for v in out.values()):
        raise errs[0]
    return dict(out)


def pending_jobs(booked, vm, probe_t, now):
    """Jobs this PC started on `vm` that the probe may not show yet: booked within JOB_BOOKING_TTL_S and at most BOOKING_SEEN_S
    before the probe (or after it).
    >>> b = [{"vm": "a", "t": 990}, {"vm": "a", "t": 900}, {"vm": "b", "t": 995}, {"vm": "a", "t": 700}, {"vm": "a", "t": 940}]
    >>> pending_jobs(b, "a", 950, 1000), pending_jobs(b, "b", 950, 1000), pending_jobs([], "a", 950, 1000)
    (2, 1, 0)
    """
    return sum(1 for j in booked if isinstance(j, dict) and j.get("vm") == vm and now - j.get("t", 0) < JOB_BOOKING_TTL_S
               and j.get("t", 0) > probe_t - BOOKING_SEEN_S)


class NoRoom(SystemExit):
    """A refusal for lack of disk: resolve_vm waits and asks again (anything else, a VM that does not answer, ends the job)."""


DISK_WAIT_POLL_S = 150  # a job that does not fit asks again this often (over PROBE_TTL_S: each try probes anew, and runs the GC)


def resolve_vm(vm, name, what, need_gb, needs_goldens, force=False, dry=False, wait_s=0, size=HEAVY):
    """resolve_once, and when the job does not fit (NoRoom) and `wait_s` > 0: the job WAITS, asking again every
    DISK_WAIT_POLL_S until a VM has the room or `wait_s` passed (then the refusal). A waiting job holds no lease and no
    booking, so it keeps nothing back from the jobs that are let in. A dry run never waits."""
    t0, said = time.time(), False
    while True:
        try:
            return resolve_once(vm, name, what, need_gb, needs_goldens, force, dry, size)
        except NoRoom as e:
            left = wait_s - (time.time() - t0)
            if dry or left <= 0:
                raise
            if not said:
                print(f"{e}", flush=True)
                print(f"[remote] no room yet: waiting up to {left / 60:.0f} min for a VM to have it (MCR_DISK_WAIT_S=0 refuses at once)", flush=True)
                said = True
            time.sleep(min(DISK_WAIT_POLL_S, max(1, left)))


def resolve_once(vm, name, what, need_gb, needs_goldens, force=False, dry=False, size=HEAVY):
    """The VM a test / clippy job runs on: `vm` as named (after the disk guard and the new-target check), or under `auto` the
    choose_vm pick. Prints the choice; SystemExit when refused. A job that starts new target dirs books them (not in a dry run).
    The VM probes, the GC and the disk guard run first, without the lock; the decision and the booking run under a short cache_lock
    (so two jobs that start at once decide one after the other), and a lock that stays busy is gone around, not an error."""
    now = time.time()
    cands = AUTO_VMS if vm == AUTO else (vm,)
    # everything that talks to a VM runs BEFORE the lock (probes in parallel, the GC, the disk guard): the lock is held only
    # around the decision from the cache and the booking write, so a hung ssh can never hold the other jobs up
    probes = probe_all(cands, now)
    if vm == AUTO:  # a VM under the GC trigger frees its idle agent dirs before the choice (an explicit VM: disk_guard)
        for v in cands:
            if probes[v] and probes[v]["free"] < GC_TRIGGER_GB * GB:
                probes[v]["free"] = gc_agent_dirs(v, probes[v]["free"])
    else:
        disk_guard(vm, need_gb, what, force)
    with cache_lock() as got:
        if not got:
            print("[remote] the probe-cache lock is busy: deciding without it (a booking may be missed by a concurrent job)", flush=True)
        live = live_reserves(load_cache().get("reserve") or [], {v: p["dirs"] for v, p in probes.items() if p}, now)
        booked = load_cache().get("jobs") or []
        key = f"{name}:{what}"
        own = {r.get("vm") for r in live if r.get("key") == key}  # the VMs where this checkout's `what` job already booked
        leases = vm_disk.read_leases(now)
        info = {}
        for v in cands:
            p = probes[v]
            if p is None:
                info[v] = None
                continue
            # the budget (docs/ref/VM-DISK.md): off the free disk go the VM's floor and what the running jobs of the other
            # checkouts may still grow (their leases); a booking of a leased checkout's test dir is that same growth: not twice.
            # A job that reuses its own test dir needs its estimate or that dir's growth (reuse_need_bytes), no longer 10 GB flat.
            full = new_target_gb("test", p["dirs"])
            held_back = vm_floor_gb(v) * GB + vm_disk.committed_bytes(leases, v, p["dirs"], full, name)
            covered = {f"{l['name']}:test" for l in leases if l.get("vm") == v}
            booked_b = reserved_bytes([r for r in live if r.get("key") not in covered], v, now, p["dirs"])
            reuse_extra = (vm_disk.reuse_need_bytes(name, p["dirs"], full, need_gb) - need_gb * GB) if what == "test" else 0
            info[v] = {"free": p["free"] - held_back - booked_b, "raw": p["free"] - held_back - reuse_extra,
                                              "goldens": p["goldens"], "target": target_present(p["dirs"], name) or v in own,
                                              "new_gb": new_target_gb(what, p["dirs"]), "jobs": p.get("tp", 0),
                                              "pending": pending_jobs(booked, v, p.get("probe_t", now), now),
                                              "load": p.get("load", 0.0), "cores": p.get("cores", 1)}
        if vm == AUTO:
            chosen, reason, notes = choose_vm(info, need_gb, needs_goldens, force, kind=what, size=size, last_vm=(load_cache().get("last_vm") or {}).get(name))
            for n in notes:
                print(f"[remote]   {n}", flush=True)
            if chosen is None:
                raise NoRoom(f"[remote] --vm auto: no VM qualifies for {what} (about {need_gb} GB"
                                 f"{', with the goldens' if needs_goldens else ''}). Name one with --vm (--force-disk overrides); "
                                 f"`remote.py status` shows the disks.")
            print(f"[remote] auto -> {chosen} ({reason})", flush=True)
        else:
            if info[vm] is None:
                raise SystemExit(f"[remote] {vm} does not answer")
            ok, text = new_target_verdict(info[vm]["free"], info[vm]["target"], what, force, info[vm]["new_gb"])
            if not ok:
                raise NoRoom(f"[remote] {vm}: {text}. Not starting. `remote.py clean-agent --vm {vm}` frees this checkout's old "
                                 f"target dirs there, or run on the other VM (--vm auto).")
            if text:
                print(f"[remote] {vm}: {text}; going on", flush=True)
            chosen = vm
        if not dry:
            present = info[chosen]["target"]
            cache = load_cache()
            cache["reserve"] = live if present else live + [new_booking(chosen, name, what, now, probes[chosen]["dirs"])]
            if what == "test":  # a slot job: the next decision counts it until the probe sees its testpar process
                cache["jobs"] = [j for j in booked if now - j.get("t", 0) < JOB_BOOKING_TTL_S] + [{"vm": chosen, "t": now}]
            cache["last_vm"] = dict(cache.get("last_vm") or {}, **{name: chosen})  # the affinity hint: where this agent's last job went
            save_cache(cache)
    return chosen




def cmd_gc(a):
    """The lease-aware GC by hand (what the coordinator runs instead of an `rm -rf` over ssh): gc_agent_dirs whatever is
    free, until --target-gb is free. --dry-run prints the plan. Then the live leases and the disk line."""
    free = free_bytes(a.vm)
    gc_agent_dirs(a.vm, free, force=True, dry=a.dry_run, target_gb=a.target_gb)
    for l in vm_disk.read_leases():
        print(f"[remote] lease: {l['name']} ({l.get('what', '?')}, vm {l.get('vm') or 'any'}, pid {l.get('pid', '?')})")
    print(disk_line(a.vm))
    return 0


def cmd_clean_agent(a):
    """Deletes this checkout's agent target dirs on the VM (target-<snapshot> and target-<snapshot>-*: the test, clippy and perf
    builds) unless a running process uses one. preland.py runs it on the VMs its jobs used (--keep skips it)."""
    busy = vm_disk.job_leases(vm_disk.read_leases(), snapname_for_cwd())
    if busy:  # a job between two steps holds no VM process (a target was deleted mid-preland that way, 2026-11-16)
        print(f"[remote] clean-agent: {len(busy)} job(s) of this checkout hold a lease ({', '.join(sorted({l.get('what', '?') for l in busy}))}): nothing removed")
        return 0
    body = f"NAME={shlex.quote(snapname_for_cwd())}\n" + IN_USE_SH + CLEAN_AGENT_SH
    rc, out, err = ssh(a.vm, "bash -s", stdin=body.encode(), check=False)
    sys.stdout.write(out.decode(errors="replace") + err.decode(errors="replace")[-500:])
    print(disk_line(a.vm))
    return 0 if rc == 0 else 1


def snapname_for(dirname):
    """The snapshot name (~/mcwt/<name> on a VM) of a checkout whose directory is called `dirname`."""
    return vm_disk.snapname(dirname)


def snapname_for_cwd():
    return snapname_for(ROOT.name)


# ---------------------------------------------------------------- golden overlays: promotion (land.py)
def promote_script(snaps):
    """The bash script (for `bash -s`) that promotes the overlay of each snapshot in `snaps` into ~/mc-rs/oracle/golden:
    golden_paths.py's source goes along (the VM may not have this commit yet). A snapshot a running process uses is skipped."""
    src = (Path(__file__).resolve().parent / "golden_paths.py").read_text(encoding="utf-8").rstrip("\n")
    parts = [IN_USE_SH, 'tmp=$(mktemp /tmp/golden_paths.XXXXXX.py)', "cat > \"$tmp\" <<'GOLDEN_PATHS_PY_EOF'", src, "GOLDEN_PATHS_PY_EOF"]
    for s in snaps:
        if not re.fullmatch(r"[A-Za-z0-9_.-]+", s):
            raise ValueError(f"bad snapshot name {s!r}")
        parts.append(
            f'ov="$HOME/{REMOTE_WT}/{s}/oracle/golden-overlay"\n'
            f'if [ -d "$ov" ] && [ ! -L "$ov" ] && [ -n "$(ls -A "$ov")" ]; then\n'
            f'  if in_use "{s}"; then echo "SKIPPED {s}: a process runs in it (a capture?); land again when it is done"\n'
            f'  else out=$(python3 -I "$tmp" promote "$ov" "$HOME/{REPO}/oracle/golden" 2>&1); rc=$?; echo "{s}: $out"; '
            f'[ $rc = 0 ] || echo "FAILED {s}: promotion exit $rc"; fi\n'
            "fi")
    parts.append('rm -f "$tmp"')
    return "\n".join(parts) + "\n"


def promote_overlays(vm, snaps):
    """Promotes the golden overlays of snapshots `snaps` on `vm` (land.py). Returns (ssh exit code, the script's output
    lines): the lines that start with FAILED / SKIPPED did not promote, `<snap>: PROMOTED <n> <bytes>` did."""
    if not snaps:
        return 0, []
    rc, out, err = ssh(vm, "bash -s", stdin=promote_script(sorted(set(snaps))).encode(), check=False, retries=2)
    text = out.decode(errors="replace") + (err.decode(errors="replace") if rc != 0 else "")
    return rc, [ln for ln in text.splitlines() if ln.strip()]


# ---------------------------------------------------------------- merged agents: snapshots / targets of landed branches
AGENT_BRANCH = "worktree-agent-"  # the PC branch of agent <id>
AGENT_DIR = re.compile(r"(?:target-)?s-agent-([A-Za-z0-9_]+)(?:-.*)?")  # s-agent-<id>, target-s-agent-<id>[-suffix]


def agent_dir_id(name):
    """The agent id of a snapshot / target dir name (~/mcwt), or None for any other dir (target-verify, target-clippy, ...).
    >>> agent_dir_id("s-agent-afd6f8f6c50e1567e"), agent_dir_id("target-s-agent-ab12-clippy"), agent_dir_id("target-clippy")
    ('afd6f8f6c50e1567e', 'ab12', None)
    """
    m = AGENT_DIR.fullmatch(name)
    return m.group(1) if m else None


def clean_merged_plan(names, merged, present, in_use=(), overlay=(), live=()):
    """What clean_merged_agents does with the dirs `names` (basenames under ~/mcwt). `merged`: the agent ids whose branch
    worktree-agent-<id> is merged into main; `present`: the ids of all local agent branches; `live`: the ids that still have
    a local worktree (a running agent, merged or not). A dir of agent <id> goes only when its id has no local worktree and
    its branch is merged or no longer exists locally; it is kept when it has a local worktree, when the branch exists and is
    not merged, when a process uses it (`in_use`) or when its golden overlay still holds files (`overlay`: unpromoted
    captures). Dirs that belong to no agent are not returned. Result: [(name, "remove" | "keep", reason)], in the order of `names`.
    >>> [a for _, a, _ in clean_merged_plan(["s-agent-a", "target-clippy", "s-agent-b"], {"a"}, {"a", "b"})]
    ['remove', 'keep']
    """
    out = []
    for n in names:
        i = agent_dir_id(n)
        if i is None:
            continue
        if i in live:
            out.append((n, "keep", f"agent {i} has a local worktree"))
        elif i not in merged and i in present:
            out.append((n, "keep", f"branch {AGENT_BRANCH}{i} is not merged into main"))
        elif n in in_use:
            out.append((n, "keep", "a process uses it"))
        elif n in overlay:
            out.append((n, "keep", "unpromoted golden overlay"))
        elif i in merged:
            out.append((n, "remove", f"branch {AGENT_BRANCH}{i} is merged into main"))
        else:
            out.append((n, "remove", f"branch {AGENT_BRANCH}{i} no longer exists"))
    return out


def local_agent_branches(root):
    """(merged, present): the agent ids of the local branches worktree-agent-<id> merged into main, and of all of them."""
    def ids(*args):
        p = subprocess.run(["git", "-C", str(root), "branch", *args, "--list", f"{AGENT_BRANCH}*", "--format=%(refname:short)"],
                           capture_output=True, text=True)
        if p.returncode != 0:
            raise SystemExit(f"[remote] git branch {' '.join(args)} failed: {p.stderr[-500:]}")
        return {ln.strip()[len(AGENT_BRANCH):] for ln in p.stdout.splitlines() if ln.strip().startswith(AGENT_BRANCH)}
    return ids("--merged", "main"), ids()


def local_agent_worktrees(root):
    """The agent ids with a local worktree: `git worktree list --porcelain` names `.../agent-<id>`, or the directory
    <root>/.claude/worktrees/agent-<id> exists (a running agent keeps its dir while its branch is unmerged or merged)."""
    p = subprocess.run(["git", "-C", str(root), "worktree", "list", "--porcelain"], capture_output=True, text=True)
    if p.returncode != 0:
        raise SystemExit(f"[remote] git worktree list failed: {p.stderr[-500:]}")
    ids = set()
    for ln in p.stdout.splitlines():
        if ln.startswith("worktree "):
            name = Path(ln[len("worktree "):].strip()).name
            if name.startswith("agent-"):
                ids.add(name[len("agent-"):])
    wt_dir = Path(root) / ".claude" / "worktrees"
    if wt_dir.is_dir():
        ids |= {d.name[len("agent-"):] for d in wt_dir.iterdir() if d.name.startswith("agent-")}
    return ids


# one row per agent dir: `AGENT <name> <in use 0/1> <overlay holds files 0/1>` (run in ~/mcwt)
MERGED_LIST_SH = IN_USE_SH + r"""
cd "$HOME/mcwt" 2>/dev/null || exit 0
for d in s-* target-s-*; do
  [ -e "$d" ] || continue
  if in_use "$d"; then u=1; else u=0; fi
  o=0; ov="$d/oracle/golden-overlay"
  if [ -d "$ov" ] && [ ! -L "$ov" ] && [ -n "$(ls -A "$ov" 2>/dev/null)" ]; then o=1; fi
  echo "AGENT $d $u $o"
done
"""
# the removal (NAMES first on stdin, checked again here: a process may have started since the listing)
MERGED_REMOVE_SH = IN_USE_SH + r"""
cd "$HOME/mcwt" 2>/dev/null || exit 0
for d in $NAMES; do
  case "$d" in */*|.*|*s-Minecraft_Rewrite*) echo "kept $d (not an agent dir)"; continue;; *s-agent-*) ;; *) echo "kept $d (not an agent dir)"; continue;; esac
  [ -e "$d" ] || continue
  if [ -L "$d" ]; then echo "kept $d (a symlink)"; continue; fi
  if in_use "$d"; then echo "kept $d (a process uses it)"; continue; fi
  ov="$d/oracle/golden-overlay"
  if [ -d "$ov" ] && [ ! -L "$ov" ] && [ -n "$(ls -A "$ov" 2>/dev/null)" ]; then echo "kept $d (unpromoted golden overlay)"; continue; fi
  if [ -e "$d/.git" ]; then git -C "$HOME/mc-rs" worktree remove --force "$HOME/mcwt/$d" 2>/dev/null || rm -rf --one-file-system "$d"; else rm -rf --one-file-system "$d"; fi
  echo "removed $d"
done
git -C "$HOME/mc-rs" worktree prune
"""


def clean_merged_agents(vm, root=ROOT):
    """Removes the snapshot and target dirs of agents whose branch is merged into main or gone from the PC's `root`
    (clean_merged_plan; s-agent-* and target-s-agent-* on the VM only). A kept dir is reported with its reason. Returns
    (0, report lines) when the VM was cleaned; (255, one line) when it could not be reached (nothing is changed)."""
    merged, present = local_agent_branches(root)
    live = local_agent_worktrees(root)
    rc, out, err = ssh(vm, "bash -s", stdin=MERGED_LIST_SH.encode(), check=False, retries=2)
    if rc == 255:
        return rc, [f"{vm}: unreachable, merged agents not cleaned"]
    if rc != 0:
        return rc, [f"{vm}: listing failed ({rc}): {err.decode(errors='replace')[-300:].strip()}"]
    rows = [f.split() for f in out.decode(errors="replace").splitlines() if f.startswith("AGENT ")]
    rows = [(r[1], r[2] == "1", r[3] == "1") for r in rows if len(r) == 4]
    if not rows:
        return 0, [f"{vm}: no agent snapshots or targets"]
    plan = clean_merged_plan([r[0] for r in rows], merged, present,
                             {r[0] for r in rows if r[1]}, {r[0] for r in rows if r[2]}, live)
    lines = [f"{vm}: kept {n} ({why})" for n, act, why in plan if act == "keep"]
    gone = [n for n, act, _ in plan if act == "remove"]
    rc, more = remove_vm_dirs(vm, gone)
    if rc != 0:
        return rc, lines + more
    return 0, (lines + more) or [f"{vm}: nothing to remove"]


# ---------------------------------------------------------------- a landed branch's VM dirs; the free-space GC (before a heavy job)
GC_TRIGGER_GB = 150  # free disk under this before a heavy job: the idle agent dirs go first (gc_agent_dirs)
GC_TARGET_GB = 220  # ... until this much is free
GC_MIN_IDLE_MIN = 30  # an agent dir untouched this long (minutes) may go
GC_WORKTREE_IDLE_MIN = 45  # ... and the target dir of an agent that still has a PC worktree (second tier, gc_plan) this long


def branch_snap(branch):
    """The VM snapshot name (~/mcwt) of the checkout of a PC branch `worktree-<dir>`: worktree-agent-<id> is s-agent-<id>.
    None for any other branch name.
    >>> branch_snap("worktree-agent-ab12"), branch_snap("main"), branch_snap("worktree-")
    ('s-agent-ab12', None, None)
    """
    if not branch.startswith("worktree-") or len(branch) == len("worktree-"):
        return None
    return snapname_for(branch[len("worktree-"):])


def snap_vm_dirs(names, snap):
    """The dirs of `names` that belong to snapshot `snap` and nothing else: the snapshot dir, its target dir and the target
    dirs of its suffixes (target-<snap>-clippy, -clippy-perf). s-agent-ab never takes s-agent-ab12's dirs.
    >>> snap_vm_dirs(["s-agent-ab", "s-agent-ab12", "target-s-agent-ab", "target-s-agent-ab-clippy", "target-s-agent-ab12", "target-clippy"], "s-agent-ab")
    ['s-agent-ab', 'target-s-agent-ab', 'target-s-agent-ab-clippy']
    """
    t = "target-" + snap
    return [n for n in names if n in (snap, t) or n.startswith(t + "-")]


def branch_vm_dirs(names, branches):
    """The sorted dirs of `names` (~/mcwt basenames on a VM) that the merged PC branches `branches` own (branch_snap,
    snap_vm_dirs); the other branches own none.
    >>> branch_vm_dirs(["s-agent-ab", "target-s-agent-ab-clippy", "s-agent-ab12", "s-Minecraft_Rewrite"], ["worktree-agent-ab", "main"])
    ['s-agent-ab', 'target-s-agent-ab-clippy']
    """
    snaps = [s for s in map(branch_snap, branches) if s]
    return sorted({n for s in snaps for n in snap_vm_dirs(names, s)})


def remove_vm_dirs(vm, names):
    """Removes these ~/mcwt dirs on the VM (MERGED_REMOVE_SH: a dir a process uses, or with an unpromoted golden overlay, is
    kept). Returns (rc, report lines)."""
    if not names:
        return 0, []
    stdin = f"NAMES={shlex.quote(' '.join(names))}\n" + MERGED_REMOVE_SH
    rc, out, err = ssh(vm, "bash -s", stdin=stdin.encode(), check=False, retries=2)
    if rc != 0:
        return rc, [f"{vm}: removal failed ({rc}): {err.decode(errors='replace')[-300:].strip()}"]
    return 0, [f"{vm}: {ln.strip()}" for ln in out.decode(errors="replace").splitlines() if ln.strip()]


def clean_branch_dirs(vm, branches):
    """After a land (land.py): removes the VM dirs of the merged PC branches `branches` (branch_vm_dirs: exact names) on `vm`.
    Returns (rc, lines); (255, one line) when the VM does not answer (one try; nothing is changed)."""
    if not any(branch_snap(b) for b in branches):
        return 0, []
    rc, out, err = ssh(vm, "bash -s", stdin=MERGED_LIST_SH.encode(), check=False, retries=1)
    if rc == 255:
        return rc, [f"{vm}: unreachable, branch dirs not cleaned"]
    if rc != 0:
        return rc, [f"{vm}: listing failed ({rc}): {err.decode(errors='replace')[-300:].strip()}"]
    names = [f.split()[1] for f in out.decode(errors="replace").splitlines() if f.startswith("AGENT ") and len(f.split()) == 4]
    gone = branch_vm_dirs(names, branches)
    if not gone:
        return 0, [f"{vm}: no dirs of the landed branches"]
    return remove_vm_dirs(vm, gone)


GC_ORPHAN_IDLE_MIN = 120  # an orphan dir (gc_orphans) untouched this long (minutes) may go: nothing modified in the last 2 hours is removed
PER_AGENT_DIR = re.compile(r"((?:[A-Za-z0-9_]+-)*?)s-agent-([A-Za-z0-9_]+)(?:-.*)?")  # [prefix-]s-agent-<id>[-suffix]


def per_agent_dir(name):
    """(prefix, agent id) of any per-agent dir under ~/mcwt: the snapshot s-agent-<id> (prefix ""), its target dir
    (target-), cross-out-s-agent-<id>-x* and the other `<kind>-s-agent-<id>*` outputs. None for the coordinator's
    s-Minecraft_Rewrite* / target-s-Minecraft_Rewrite*, target-verify, jobs, reports and every other name.
    >>> [per_agent_dir(n) for n in ("s-agent-a1-x", "target-s-agent-a1-clippy", "cross-out-s-agent-a1-x-v2", "atm6-scene-s-agent-a1", "s-Minecraft_Rewrite", "target-s-Minecraft_Rewrite-x", "jobs", "target-verify")]
    [('', 'a1'), ('target-', 'a1'), ('cross-out-', 'a1'), ('atm6-scene-', 'a1'), None, None, None, None]
    """
    m = PER_AGENT_DIR.fullmatch(name)
    return (m.group(1), m.group(2)) if m else None


def gc_orphans(entries, leased=(), protected=(), min_idle=GC_ORPHAN_IDLE_MIN):
    """The orphan per-agent dirs among `entries` ({name, idle, bytes, in_use}), oldest first, whatever their agent's PC worktree:
    a target-s-agent-<id>* dir with no s-agent-<id>* snapshot dir it belongs to (its workspace is gone) and every other
    `<kind>-s-agent-<id>*` dir (cross-out-..., atm6-scene-...). An agent id with ANY lease in `leased` (snapshot names:
    vm_disk.leased_names) keeps all its dirs; so does a dir a process uses, one in `protected` (unpromoted golden overlays)
    or one modified in the last `min_idle` minutes. The snapshots themselves are no orphans (gc_plan's other tiers), and the
    coordinator's s-Minecraft_Rewrite* dirs never match (per_agent_dir). Pure: [(name, bytes)].
    >>> e = lambda n, idle=999, gb=1, use=False: {"name": n, "idle": idle, "bytes": gb * GB, "in_use": use}
    >>> es = [e("s-agent-a"), e("target-s-agent-a"), e("target-s-agent-b", 500), e("target-s-agent-b-clippy", 600), e("cross-out-s-agent-a-x", 700), e("cross-out-s-agent-c-x", 119), e("target-s-Minecraft_Rewrite"), e("target-s-agent-d", use=True), e("cross-out-s-agent-l-x"), e("target-verify")]
    >>> [n for n, _ in gc_orphans(es, leased={"s-agent-l-x"})]
    ['cross-out-s-agent-a-x', 'target-s-agent-b-clippy', 'target-s-agent-b']
    """
    snaps = {}
    for e in entries:
        k = per_agent_dir(e["name"])
        if k and k[0] == "":
            snaps.setdefault(k[1], []).append(e["name"])
    lease_ids = {k[1] for k in map(per_agent_dir, leased) if k}
    out = []
    for e in entries:
        k = per_agent_dir(e["name"])
        if k is None or k[0] == "" or k[1] in lease_ids or e["in_use"] or e["idle"] < min_idle or e["name"] in protected:
            continue
        if vm_disk.lease_owns(leased, e["name"]):
            continue
        if k[0] == "target-" and any(e["name"] == "target-" + s or e["name"].startswith("target-" + s + "-") for s in snaps.get(k[1], ())):
            continue  # its workspace is still there
        out.append(e)
    out.sort(key=lambda e: -e["idle"])
    return [(e["name"], e["bytes"]) for e in out]


def gc_plan(entries, free, live, protected=(), target=GC_TARGET_GB * GB, min_idle=GC_MIN_IDLE_MIN, leased=(), aware=(),
            worktree_idle=GC_WORKTREE_IDLE_MIN, orphans=False, all_orphans=False):
    """The agent dirs to delete, oldest first, until `target` bytes are free: an s-agent-* / target-s-agent-* dir (agent_dir_id)
    whose agent id is not in `live` (has a PC worktree), that no process uses, that is untouched for `min_idle` minutes and whose
    snapshot is not in `protected` (unpromoted golden overlays). Result: [(name, bytes)].
    The lease rules (vm_disk): a dir of a checkout in `leased` (snapshot names with a live lease: a queued or running job, a
    preland between two steps) NEVER goes, whatever its age. Second tier, only when the first does not reach `target`: the
    target dirs (never the snapshot) of agents that still have a PC worktree, when that worktree is in `aware` (its scripts
    take leases, so "no lease" means "no job": an older checkout cannot say that and keeps the old protection) and the dir is
    untouched for `worktree_idle` minutes. Each dir goes whole: the agent's next job builds it again from sccache.
    `orphans` (gc_agent_dirs sets it) adds gc_orphans as a tier between the two: the dead target / cross-out dirs of agents
    with no lease, whatever their worktree (a PC worktree stays long after its VM workspace is gone); `all_orphans` (the
    manual `remote.py gc`) takes every one of them even past `target`.
    >>> e2 = lambda n, idle, gb, use=0: {"name": n, "idle": idle, "bytes": gb * GB, "in_use": bool(use)}
    >>> es = [e2("target-s-agent-a", 60, 50), e2("s-agent-a", 60, 1), e2("target-s-agent-b", 60, 50), e2("target-s-agent-c", 60, 50), e2("target-s-agent-d", 40, 50), e2("s-agent-z", 60, 5)]
    >>> [n for n, _ in gc_plan(es, 0, {"a", "b", "c", "d"}, target=500 * GB, leased={"s-agent-b"}, aware={"a", "b", "d"})]
    ['s-agent-z', 'target-s-agent-a']
    >>> e = lambda n, idle, gb, use=0: {"name": n, "idle": idle, "bytes": gb * GB, "in_use": bool(use)}
    >>> [n for n, _ in gc_plan([e("s-agent-a", 400, 50), e("target-s-agent-a", 400, 40), e("s-agent-b", 900, 30), e("s-agent-c", 900, 30, 1), e("s-agent-d", 100, 30), e("target-verify", 999, 9)], 10 * GB, {"c"}, target=100 * GB)]
    ['s-agent-b', 's-agent-a', 'target-s-agent-a']
    """
    cands, second = [], []
    for e in entries:
        i = agent_dir_id(e["name"])
        if i is None or e["in_use"] or e["idle"] < min_idle or e["name"] in protected or vm_disk.lease_owns(leased, e["name"]):
            continue
        if i not in live:
            cands.append(e)
        elif i in aware and e["name"].startswith("target-") and e["idle"] >= worktree_idle:
            second.append(e)
    cands.sort(key=lambda e: -e["idle"])  # oldest first (the sort is stable: a target dir follows its snapshot of the same age)
    second.sort(key=lambda e: -e["idle"])
    out, got = [], free
    for e in cands:
        if got >= target:
            break
        out.append((e["name"], e["bytes"]))
        got += e["bytes"]
    if orphans:
        taken = {n for n, _ in out}
        for n, b in gc_orphans(entries, leased, protected):
            if n in taken:
                continue
            if got >= target and not all_orphans:
                break
            out.append((n, b))
            got += b
    taken = {n for n, _ in out}
    for e in second:
        if got >= target:
            break
        if e["name"] not in taken:
            out.append((e["name"], e["bytes"]))
            got += e["bytes"]
    return out


def lease_aware_worktrees(root, ids):
    """The agent ids of `ids` whose PC worktree has tools/scripts/vm_disk.py: its jobs take leases (gc_plan's second tier)."""
    out = set()
    for i in ids:
        for base in (worktree.WT, Path(root) / ".claude" / "worktrees"):
            if (base / f"agent-{i}" / "tools" / "scripts" / "vm_disk.py").is_file():
                out.add(i)
    return out


def gc_agent_dirs(vm, free, root=ROOT, force=False, dry=False, target_gb=GC_TARGET_GB):
    """The free-space GC before a heavy job (disk_guard; resolve_vm for --vm auto): when `free` bytes are under GC_TRIGGER_GB,
    removes the gc_plan dirs (idle, not leased, not in use, no unpromoted overlay; agents without a PC worktree first) until
    `target_gb` is free, prints what it removed and returns the free bytes now. At or above the trigger nothing happens and
    `free` comes back. `force` (`remote.py gc`) runs it whatever is free; `dry` prints the plan and removes nothing."""
    if free >= GC_TRIGGER_GB * GB and not force:
        return free
    try:
        live = local_agent_worktrees(root)
    except SystemExit as e:  # no PC worktree list: delete nothing
        print(f"[remote] {vm}: GC skipped ({e})", flush=True)
        return free
    leased = vm_disk.leased_names(vm_disk.read_leases())
    _, out, _ = ssh(vm, "bash -s", stdin=LIST_DIRS.encode(), check=False)
    text = out.decode(errors="replace")
    free2, entries = parse_listing(text)
    plan = gc_plan(entries, free if free2 is None else free2, live, {o["snap"] for o in parse_overlays(text)}, target=target_gb * GB,
                   leased=leased, aware=lease_aware_worktrees(root, live), orphans=True, all_orphans=force)
    kept = sorted(e["name"] for e in entries if vm_disk.lease_owns(leased, e["name"]))
    print(f"[remote] {vm}: {free / GB:.1f} GB free" + ("" if force else f", under {GC_TRIGGER_GB} GB") + ": "
          + (f"removing {len(plan)} idle agent dir(s) to reach {target_gb} GB" if plan else "no idle agent dir to remove")
          + (f"; leased, kept: {' '.join(kept)}" if kept else ""), flush=True)
    if dry:
        for n, b in plan:
            print(f"[remote]   would remove {n} ({b / GB:.1f} GB)", flush=True)
        print(f"[remote] {vm}: would remove {len(plan)} dir(s), {sum(b for _, b in plan) / GB:.1f} GB in all", flush=True)
        return free
    if not plan:
        return free
    _, lines = remove_vm_dirs(vm, [n for n, _ in plan])
    for ln in lines:
        print(f"[remote]   {ln}", flush=True)
    return free_bytes(vm)


# ---------------------------------------------------------------- commands
def cmd_sync(a):
    sha = worktree.rev_parse(a.rev) if a.rev else snapshot_commit()
    sync(a.vm, [sha])
    print(f"[remote] {a.vm} has {sha[:8]}")
    return 0


def goldens_note(vm):
    _, out, _ = ssh(vm, f"ls ~/{REPO}/oracle/golden | wc -l; pgrep -f 'tools/scripts/oracle.py' >/dev/null && echo capture-running || true")
    return out.decode().split()


VERIFY_TARGETS = ["target-verify", "target-verify-perf", "target-clippy", "target-clippy-perf"]  # verify.py's dirs under ~/mcwt


def cmd_verify(a):
    disk_guard(a.vm, disk_estimate_gb("verify"), "verify", a.force_disk)
    sha = worktree.rev_parse(a.rev)
    short = sha[:8]
    t0 = time.time()
    sync(a.vm, [sha])
    note = goldens_note(a.vm)
    print(f"[remote] goldens on {a.vm}: {note[0]} files{'; a capture is still running there' if 'capture-running' in note else ''}", flush=True)
    flags = (["--no-clippy"] if a.no_clippy else []) + (["--perf-layer"] if a.perf_layer else []) + (["--export"] if a.export else [])
    flags += ["--release-only"] if getattr(a, "release_only", False) else []
    extra = "".join(f" {f}" for f in flags)
    # from a worktree the verify snapshot reads that worktree's snapshot overlay too (its unlanded goldens)
    env = {"OVERLAY_SRC": f"$HOME/{REMOTE_WT}/{snapname_for_cwd()}"} if overlay_mode() == "1" else {}
    env.update(job_env(a))  # MCR_HEAVY_CLASS=0 from land.py --full: the gate's verify takes the land lane, not class 3 behind agent jobs
    job, rc = run(a.vm, "verify", "verify-snap", sha,
                  target_prep(VERIFY_TARGETS, "verify", env, 0) +  # by the stamp only: a verify dir holds two profiles and is deleted after the gate
                  f"python3 -I tools/scripts/verify.py {sha}{extra}", env)
    REPORTS.mkdir(parents=True, exist_ok=True)
    for ext in ("json", "txt"):
        scp_from(a.vm, f"mcwt/reports/verify-{short}.{ext}", REPORTS / f"verify-{short}-{a.vm}.{ext}")
    ok = rc == 0
    print(f"report: {REPORTS / ('verify-' + short + '-' + a.vm + '.json')}")
    print(f"VERIFY {'OK' if ok else 'FAILED'} {short} in {time.time() - t0:.0f}s (remote {a.vm})", flush=True)
    return 0 if ok else 1


def job_env(a):
    """Extra exports for a job: --no-sccache sets MCR_NO_SCCACHE=1 (tools/env.sh and testpar.cargo_env then skip the shared
    compile cache; for timing a cold build or ruling the cache out). MCR_HEAVY_CLASS of this process (land.py sets 0: the land's
    check goes first in the VM slot queue, testpar.job_class) is passed on.
    >>> from unittest import mock
    >>> with mock.patch.dict(os.environ, {"MCR_HEAVY_CLASS": ""}): job_env(argparse.Namespace(no_sccache=True))
    {'MCR_NO_SCCACHE': '1'}
    """
    env = {"MCR_NO_SCCACHE": "1"} if getattr(a, "no_sccache", False) else {}
    if os.environ.get("MCR_HEAVY_CLASS", "").isdigit():
        env["MCR_HEAVY_CLASS"] = os.environ["MCR_HEAVY_CLASS"]
    return env


REPORTS_DIR_SH = 'mkdir -p "$HOME/mcwt/reports"; '  # testpar writes its --report there: a fresh VM (civo, 2026-11-19) has no such dir until the first perf job
JOB_JOBS = DEFAULT_JOBS  # CARGO_BUILD_JOBS of a VM cargo job without a VMS "jobs" row: slots x jobs = the vCPU (2026-11-10: -j16 per job gave load 50-95)
CLIPPY_LOCK = "/tmp/mcwt-locks/heavy-clippy.lock"  # one clippy job at a time on a VM (flock); the wait is bounded
CLIPPY_LOCK_WAIT_S = 7200


def clippy_passes(crates=(), one_pass=False):
    """[(label, cargo args, target dir suffix)] of `remote.py clippy`. Default: verify.CLIPPY_PASSES (the land's two workspace
    passes). `one_pass` (preland --quick): ONE pass, the shipped feature set (the perf-layer pass: verify.PERF_FEATURES,
    --all-targets), over `-p crate ...` when `crates` is given (a `pkg/feature` flag only for a selected pkg: cargo refuses it
    otherwise), else the workspace. Both passes are the same fn the agents' and the land's clippy share.
    >>> [(l, s) for l, _, s in clippy_passes()]
    [('clippy', 'clippy'), ('clippy perf-layer', 'clippy-perf')]
    >>> [a for _, a, _ in clippy_passes(["mc-core"], True)]
    [('-p', 'mc-core', '--all-targets')]
    >>> clippy_passes(["client"], True)[0][1][:4]
    ('-p', 'client', '--all-targets', '--features')
    >>> clippy_passes([], True)[0][1][:2]
    ('--workspace', '--all-targets')
    """
    if not one_pass:
        return [(label, cargs, suffix) for (label, cargs, _t), suffix in zip(verify.CLIPPY_PASSES, ("clippy", "clippy-perf"))]
    sel = ["--workspace"] if not crates else [x for c in crates for x in ("-p", c)]
    feats = [x for f in verify.PERF_FEATURES if not crates or f.split("/")[0] in crates for x in ("--features", f)]
    return [("clippy perf-layer", (*sel, "--all-targets", *feats), "clippy-perf")]


def clippy_body(name, passes, jobs=JOB_JOBS):
    """The shell body of the clippy job: the passes in order under flock (one clippy at a time per VM, CLIPPY_LOCK_WAIT_S
    bounded), CARGO_BUILD_JOBS=`jobs` (vm_jobs of the VM). The cargo path comes first, as before."""
    lint = "grep -E '^(error|warning)' -A6 | grep -v 'could not compile' | head -120"
    inner = (f"export CARGO_BUILD_JOBS={jobs}; "
             "C=$(python3 -I -c 'import sys; sys.path.insert(0, \"tools/scripts\"); import testpar; print(testpar.cargo_exe(testpar.cargo_env()))'); rc=0; ")
    for label, cargs, suffix in passes:
        inner += (f"$C clippy {' '.join(shlex.quote(x) for x in cargs)} --target-dir \"$HOME/mcwt/target-{name}-{suffix}\" -- -D warnings 2>&1 | {lint}; "
                  f"[ ${{PIPESTATUS[0]}} -eq 0 ] || {{ rc=1; echo '[clippy] {label} FAILED'; }}; ")
    inner += "exit $rc"
    return (f"mkdir -p /tmp/mcwt-locks; flock -w {CLIPPY_LOCK_WAIT_S} -E 99 {CLIPPY_LOCK} bash -c {shlex.quote(inner)} || lrc=$?; "
            "[ \"${lrc:-0}\" -ne 99 ] || echo '[clippy] FAILED: the clippy lock was not free within the wait'; exit ${lrc:-0}")


def target_prep(dirs, kind, env=None, cap_gb=None):
    """The shell prefix of a job that builds in the agent target dirs `dirs` (vm_disk.target_prep_sh): the stamp is that of
    the profile exports start_job gives a `kind` job with `env`; a dir with another stamp or over the recycle cap is wiped
    whole unless a process uses it (`cap_gb` 0: by the stamp only). Before cargo, and outside any `bash -c` that names the dir (in_use reads command lines).
    >>> p = target_prep(["target-s-x"], "test", {}); "mcr_target_prep target-s-x" in p, "in_use()" in p
    (True, True)
    """
    sig = vm_disk.profile_sig({**vm_disk.lean_env(kind), **(env or {})})
    return vm_disk.target_prep_sh(dirs, sig, vm_disk.recycle_gb() if cap_gb is None else cap_gb, IN_USE_SH)


MIN_SHARE = 4  # fewest cores (cargo -j / test workers) a heavy job gets, however many slots share a small VM


def slot_cores(nproc, slots):
    """Cores one heavy job sizes its cargo -j and testpar workers to: the VM's cores split over its heavy slots, at least
    MIN_SHARE (two land checks on the 32 vCPU ovh each took the whole box: load 100+, timing tests timed out).
    >>> [slot_cores(16, 1), slot_cores(32, 2), slot_cores(16, 2), slot_cores(4, 1), slot_cores(4, 2), slot_cores(8, 0)]
    [16, 16, 8, 4, 4, 8]
    """
    return max(MIN_SHARE, nproc // max(1, slots))


def share_sh(slots):
    """Shell for `J=slot_cores(nproc, slots)`, computed on the VM.
    >>> share_sh(2)
    'J=$(( $(nproc) / 2 )); [ "$J" -ge 4 ] || J=4; '
    """
    return f'J=$(( $(nproc) / {max(1, slots)} )); [ "$J" -ge {MIN_SHARE} ] || J={MIN_SHARE}; '


def test_workers_sh(slots, args, env=None):
    """The shell prefix of a `remote.py test` job that sets J = slot_cores (the VM's nproc / its heavy slots, at least 4): 2 x 16
    workers on 32 vCPU instead of 2 x 30. The land's class 0 (MCR_HEAVY_CLASS=0, its own lock beside the slots) gets the same
    share. Empty for a job that names its own -j and for a `-k` job (testpar caps it at K_LANE_J: it runs in the short lane);
    the caller adds `-j "$J"` only then.
    >>> test_workers_sh(2, ["--profile", "release"], {})
    'J=$(( $(nproc) / 2 )); [ "$J" -ge 4 ] || J=4; '
    >>> [test_workers_sh(2, x, {}) for x in (["-k", "a"], ["-j", "3"], ["-j4"])]
    ['', '', '']
    >>> test_workers_sh(2, [], {"MCR_HEAVY_CLASS": "0"}) == share_sh(2)
    True
    """
    if "-k" in args or any(x == "-j" or (x.startswith("-j") and x[2:].isdigit()) for x in args):
        return ""
    return share_sh(slots)


def cmd_test(a):
    if not a.args:
        raise SystemExit("usage: remote.py test [--vm auto|azure|oracle|aws] [--no-goldens] [--dry-run] -- <testpar args>")
    name = snapname_for_cwd()
    vm = resolve_vm(a.vm, name, "test", disk_estimate_gb("test"), not a.no_goldens, a.force_disk, a.dry_run, vm_disk.wait_s(), test_size(a.args))
    if a.dry_run:
        print(f"[remote] test would run on {vm} (dry run: nothing started)")
        return 0
    vm_disk.hold(name, "test", vm)  # until this process ends: the GC keeps the dirs, the next admissions count their growth
    sha = snapshot_commit()
    sync(vm, [sha])
    args = " ".join(shlex.quote(x) for x in a.args)
    wsh = test_workers_sh(vm_slots(vm), a.args)
    jflag = '-j "$J" ' if wsh else ""
    cj = vm_jobs(vm)  # cargo -j: the VMS row's jobs, never above the slot's share of the cores
    job, rc = run(vm, "test", name, sha,
                  target_prep(target_dirs(name, "test"), "test", job_env(a)) +
                  f"{REPORTS_DIR_SH}{share_sh(vm_slots(vm))}export CARGO_BUILD_JOBS=$(( J < {cj} ? J : {cj} )) MCR_HEAVY_SLOTS={vm_slots(vm)}; python3 -I tools/scripts/testpar.py --root \"$PWD\" --target-dir \"$HOME/mcwt/target-{name}\" "
                  f"{jflag}--report \"$HOME/mcwt/reports/test-{name}.json\" {args}", job_env(a))
    REPORTS.mkdir(parents=True, exist_ok=True)
    scp_from(vm, f"mcwt/reports/test-{name}.json", REPORTS / f"test-{name}-{vm}.json")
    return rc


def cmd_clippy(a):
    """verify.py's two clippy passes (default `--workspace --release --tests`, perf layer `--all-targets` with
    PERF_FEATURES) on the current work (uncommitted included, like `test`), in the caller's own snapshot and target dirs,
    so agents can lint without `verify` (which shares one VM dir). Prints the first complaints, then CLIPPY OK / FAILED."""
    if a.package and not a.one_pass:
        raise SystemExit("remote.py clippy: -p CRATE needs --one-pass (the two-pass form lints the whole workspace)")
    name = snapname_for_cwd()
    vm = resolve_vm(a.vm, name, "clippy", disk_estimate_gb("test"), False, a.force_disk, a.dry_run, vm_disk.wait_s(), job_size(a.package) if a.one_pass else HEAVY)
    if a.dry_run:
        print(f"[remote] clippy would run on {vm} (dry run: nothing started)")
        return 0
    vm_disk.hold(name, "clippy", None)  # protects the dirs from the GC; a lint dir is small: nothing committed
    sha = snapshot_commit()
    sync(vm, [sha])
    passes = clippy_passes(a.package, a.one_pass)
    cmd = target_prep([f"target-{name}-{suffix}" for _, _, suffix in passes], "test", job_env(a)) + clippy_body(name, passes, vm_jobs(vm))
    # its own snapshot dir (a `remote.py test` of the same checkout may run at the same time, e.g. under preland.py)
    job, rc = run(vm, "test", name + "-lint", sha, cmd, job_env(a))
    print(f"CLIPPY {'OK' if rc == 0 else 'FAILED'} {sha[:8]} (remote {vm})", flush=True)
    return rc


def cmd_sccache(a):
    """The shared compile cache on a VM: its statistics (hit rate, size of the cache directory)."""
    z = "$SC --zero-stats >/dev/null; " if a.zero else ""
    cmd = ('SC=$HOME/mc-rs/tools/rust/sccache/sccache; [ -x "$SC" ] || { echo "no sccache on this VM (tools/scripts/cloud_setup.sh installs it)"; exit 1; }; '
           'export SCCACHE_DIR=/tmp/mcwt-sccache SCCACHE_CACHE_SIZE=40G; ' + z + '$SC --show-stats | grep -E "Compile requests|Cache hits|Cache misses|Non-cacheable|Cache size|Max cache"; '
           'du -sh /tmp/mcwt-sccache 2>/dev/null')
    rc, out, err = ssh(a.vm, cmd, check=False)
    sys.stdout.write(out.decode(errors="replace") + err.decode(errors="replace"))
    return rc


def cmd_perf(a):
    """perfbench.py on a VM (docs/SERVER_PERF.md section 4): one job builds perf_probe at each --rev (A, then B), runs the
    two sides interleaved for --rounds rounds and profiles each side once with perf record. No --rev benches the current
    work (uncommitted included, like `test`). The job's log has the table; the JSON comes back to U:/mcwt/reports/."""
    if len(a.rev) > 2:
        raise SystemExit("usage: remote.py perf [--rev A [--rev B]] ... (two revisions: A is before, B is after)")
    a.phases = perfbench.resolve_phases(a.scene, a.phases)
    disk_guard(a.vm, disk_estimate_gb("test"), "perf", a.force_disk)
    # the job runs perfbench.py from the current work (its probe source is the one both sides get); the revisions are
    # checked out inside the job, each with that probe source
    tool = snapshot_commit()
    shas = [git("rev-parse", "--verify", "-q", f"{r}^{{commit}}") for r in a.rev]
    sync(a.vm, [tool, *shas])
    name = snapname_for_cwd()
    revs = " ".join(f"--rev {s}" for s in shas)
    body = (f"mkdir -p \"$HOME/mcwt/reports\" && python3 -I tools/scripts/perfbench.py {revs} --rounds {int(a.rounds)} "
            f"--phases {' '.join(shlex.quote(x) for x in a.phases)} {'--no-profile ' if a.no_profile else ''}{'--callgraph ' if a.callgraph else ''}"
            f"{('--max-load ' + str(a.max_load) + ' ') if a.max_load is not None else ''}{('--probe-args ' + shlex.quote(a.probe_args) + ' ') if a.probe_args else ''}{('--probe-args-b ' + shlex.quote(a.probe_args_b) + ' ') if a.probe_args_b is not None else ''}"
            f"--out \"$HOME/mcwt/perfbench/{name}\" --target \"$HOME/mcwt/target-{name}-perf\" "
            f"--report \"$HOME/mcwt/reports/perf-{name}.json\"")
    job, rc = run(a.vm, "perf", name, tool, body)
    REPORTS.mkdir(parents=True, exist_ok=True)
    scp_from(a.vm, f"mcwt/reports/perf-{name}.json", REPORTS / f"perf-{name}-{a.vm}.json")
    ticks = REPORTS / f"perf-{name}-{a.vm}-ticks"  # the per-tick logs (phase, tick, cpu us, instructions, cycles) of every run
    ticks.mkdir(parents=True, exist_ok=True)
    scp_from(a.vm, f"mcwt/perfbench/{name}/ticks-*.csv", ticks)
    if getattr(a, "world_out", None):  # stress.py: the world the (last) probe run left in its work dir (`save` phase), for the client scenarios
        side = "B" if len(a.rev) == 2 else "R"
        dest = Path(a.world_out)
        dest.parent.mkdir(parents=True, exist_ok=True)
        if not scp_from(a.vm, f"mcwt/perfbench/{name}/work-{side}/world", dest.parent / (dest.name + ".tmp"), recursive=True):
            raise SystemExit(f"[remote] could not fetch the probe's world to {dest}")
        shutil.rmtree(dest, ignore_errors=True)
        (dest.parent / (dest.name + ".tmp")).rename(dest)
        scp_from(a.vm, f"mcwt/perfbench/{name}/run-{side}-1.txt", dest.parent / (dest.name + ".log"))  # the probe's log: spawn, notes
    if a.callgraph:  # the collapsed stacks (tools/scripts/perf_stacks.py reads them)
        dest = REPORTS / f"perf-{name}-{a.vm}-stacks"
        dest.mkdir(parents=True, exist_ok=True)
        scp_from(a.vm, f"mcwt/perfbench/{name}/stacks-*.txt", dest)
    print(f"PERF {'OK' if rc == 0 else 'FAILED'} {'/'.join(s[:8] for s in shas) or tool[:8]} (remote {a.vm}, report {REPORTS / f'perf-{name}-{a.vm}.json'})", flush=True)
    return rc


def cmd_capture(a):
    overlay = overlay_mode() == "1"
    shadow = capture_shadow_bytes(a.vm, a.suites) if overlay else 0
    what = f"capture of {len(a.suites)} suite(s)" + (f" (+{shadow / GB:.1f} GB overlay copy of the shared goldens)" if shadow else "")
    disk_guard(a.vm, disk_estimate_gb("capture", suites=a.suites, shadow_bytes=shadow), what, a.force_disk)
    sha = snapshot_commit()
    sync(a.vm, [sha])
    name = snapname_for_cwd()
    suites = " ".join(shlex.quote(s) for s in a.suites)
    job, rc = run(a.vm, "capture", name, sha, f"python3 -I tools/scripts/oracle.py -j {a.j} {suites}")
    where = f"~/{REMOTE_WT}/{name}/oracle/golden-overlay (this worktree's own; land.py promotes it)" if overlay else f"~/{REPO}/oracle/golden"
    print(f"[remote] capture exit {rc}; goldens are in {where} on {a.vm} (never copied off)")
    return rc


def cmd_mutate(a):
    disk_guard(a.vm, disk_estimate_gb("mutate", a.n), f"mutate -n {a.n}", a.force_disk)
    sha = snapshot_commit()
    sync(a.vm, [sha])
    name = snapname_for_cwd()
    tests = " ".join("--test " + shlex.quote(t) for t in a.test)
    extra = " ".join(shlex.quote(x) for x in a.extra)
    marker = f"$HOME/mcwt/jobs/mut-start-{int(time.time())}"
    job, rc = run(a.vm, "mutate", name, sha,
                  f"touch {marker}\npython3 -I tools/scripts/mutate.py {shlex.quote(a.file)} {tests} -n {a.n} {extra}")
    _, out, _ = ssh(a.vm, f"cd ~/mcwt/reports 2>/dev/null && find . -maxdepth 1 -mindepth 1 -type d -newer {marker} | head -1", check=False)
    rep = out.decode().strip().lstrip("./")
    if rep:
        REPORTS.mkdir(parents=True, exist_ok=True)
        ok = scp_from(a.vm, f"mcwt/reports/{rep}", REPORTS, recursive=True)
        print(f"[remote] report {'fetched to ' + str(REPORTS / rep) if ok else 'could not be fetched: ' + rep}")
    ssh(a.vm, f"rm -f {marker}", check=False)
    if a.n > 1:
        # target0 stays warm; the other workers' target dirs (11-18 GB each) go, unless a process still uses one
        script = IN_USE_SH + (f'cd "$HOME/mcwt" 2>/dev/null || exit 0\nfor i in $(seq 1 {a.n - 1}); do d=target$i; [ -d "$d" ] || continue\n'
                              'if in_use "$d"; then echo "kept $d (in use)"; else rm -rf "$d"; echo "removed $d"; fi; done\n')
        _, out, _ = ssh(a.vm, "bash -s", stdin=script.encode(), check=False)
        print("[remote] " + (out.decode().strip().replace("\n", "; ") or "no extra target dirs to remove"), flush=True)
    print(disk_line(a.vm), flush=True)
    return rc


def cmd_status(a):
    print(disk_line(a.vm))
    _, out, _ = ssh(a.vm, f"uptime; nproc; free -g | sed -n 2p; df -h ~ | tail -1; ls ~/{REPO}/oracle/golden | wc -l; "
                          "ls /tmp/mcwt-locks 2>/dev/null | tr '\\n' ' '; echo; "
                          "ps -eo pid,etime,pcpu,args --sort=-pcpu | grep -E 'testpar|mutate|oracle.py|verify.py|cargo|java' | grep -v grep | cut -c1-150 | head -12; "
                          "ls -d ~/mcwt/jobs/*/ 2>/dev/null | tail -5")
    sys.stdout.write(out.decode())
    _, ov, _ = ssh(a.vm, "bash -s", stdin=OVERLAYS_SH.encode(), check=False)
    print("\n".join(format_overlays(parse_overlays(ov.decode()))))
    # the Rust version of this VM against the pin (rust-toolchain.toml; tools/scripts/rust_pin.py)
    rc, rv, _ = ssh(a.vm, f"cd ~/{REPO} 2>/dev/null && . tools/env.sh >/dev/null 2>&1; rustc -V", check=False)
    print(rust_pin.check_line(a.vm, rv.decode() if rc == 0 else "", rust_pin.pinned_version()))
    return 0


CLEAN = r"""
set -u
days=%d
cd "$HOME/mcwt" 2>/dev/null || exit 0
# running jobs / locks keep their dirs: only touch things idle for N days (mtime of the dir)
for d in $(find . -maxdepth 1 -mindepth 1 -type d \( -name 'w[0-9]*' -o -name 's-*' -o -name 'target*' -o -name 'verify*' \) -mtime +$days); do
  case "$d" in ./target-verify|./target-clippy) [ "$FULL" = 1 ] || continue;; esac
  # a snapshot whose golden overlay still holds files (unlanded captures) stays until land.py promotes them
  if [ -d "$d/oracle/golden-overlay" ] && [ ! -L "$d/oracle/golden-overlay" ] && [ -n "$(ls -A "$d/oracle/golden-overlay" 2>/dev/null)" ]; then echo "kept $d (unpromoted golden overlay)"; continue; fi
  if [ -e "$d/.git" ]; then git -C "$HOME/mc-rs" worktree remove --force "$d" 2>/dev/null || rm -rf "$d"; else rm -rf "$d"; fi
  echo "removed $d"
done
find jobs -maxdepth 1 -mindepth 1 -type d -mtime +$days -exec rm -rf {} + 2>/dev/null
find reports -maxdepth 1 -mindepth 1 -mtime +30 -exec rm -rf {} + 2>/dev/null
git -C "$HOME/mc-rs" worktree prune
for r in $(git -C "$HOME/mc-rs" for-each-ref --format='%%(refname)' 'refs/pc/'); do git -C "$HOME/mc-rs" update-ref -d $r; done
rm -f /tmp/mcrs-*.bundle
df -h "$HOME" | tail -1
"""


def cmd_clean(a):
    # --days 0/1 also sweeps the shared verify / clippy targets and other agents' dirs (dir mtime does not move while a job writes inside):
    # agents ran it by mistake twice on 2026-10-21; clean-merged is the safe sweep
    if a.days < 2 and not a.force:
        print(f"[remote] refused: clean --days {a.days} also deletes the shared verify targets and other agents' work dirs; "
              f"use `remote.py clean-merged --vm {a.vm}` (or delete only your own dirs), or add --force if the coordinator asked for it")
        return 2
    _, out, _ = ssh(a.vm, f"FULL={1 if a.full else 0} bash -s", stdin=(CLEAN % a.days).encode())
    sys.stdout.write(out.decode())
    print(disk_line(a.vm))
    return 0


def cmd_disk(a):
    """Dry-run of the guard: prints the estimate, the free space and the deletable dirs; exit 1 when a job would be refused."""
    suites = ["all"] if a.count == "all" else ["s"] * int(a.count or 1)
    n = 1 if a.count == "all" else int(a.count or 1)
    need = disk_estimate_gb(a.job, n, suites)
    print(disk_line(a.vm))
    _, out, _ = ssh(a.vm, "bash -s", stdin=LIST_DIRS.encode(), check=False)
    free, entries = parse_listing(out.decode())
    free = free_bytes(a.vm) if free is None else free
    ok = free >= need * GB
    overlays = parse_overlays(out.decode())
    print(f"[remote] {a.job}{' ' + a.count if a.count else ''} needs about {need} GB: {'would start' if ok else 'would be REFUSED'}")
    if not ok:
        print(format_refusal(a.vm, a.job, need, free, pick_deletable(entries, {o["snap"] for o in overlays}), overlays))
    else:
        print("\n".join(format_overlays(overlays)))
    return 0 if ok else 1


def cmd_attach(a):
    return follow(a.vm, a.job)


def cmd_promote(a):
    """Promotes the golden overlays of the worktrees named (their directory names, e.g. agent-ab12...) on the VM: what land.py
    does after a merge; for a retry after it reported a VM unreachable or a snapshot busy."""
    rc, lines = promote_overlays(a.vm, [snapname_for(n) for n in a.names])
    print("\n".join(lines) or "[remote] nothing to promote")
    return 1 if rc != 0 or any("FAILED" in ln or ln.startswith("SKIPPED") for ln in lines) else 0


def cmd_clean_merged(a):
    """Removes the snapshots / targets of the merged (or gone) agent branches on the VM (land.py runs this itself)."""
    rc, lines = clean_merged_agents(a.vm)
    print("\n".join(lines))
    return 0 if rc == 0 else 1


def cmd_nightly(a):
    """Prints the newest nightly report from the VM (nightly.py --latest); the nightly itself runs there, unattended."""
    rc, out, err = ssh(a.vm, "python3 -I ~/mcwt/nightly/nightly.py --latest", check=False)
    if rc != 0:
        print(f"[remote] no nightly on {a.vm} (rc {rc}): {err.decode(errors='replace')[-400:]}")
        return 1
    sys.stdout.write(out.decode("utf-8", "replace"))
    return 0


def main(argv):
    global SUMMARY
    if "--" in argv:
        i = argv.index("--")
        argv, tail = argv[:i], argv[i + 1:]
    else:
        tail = []
    SUMMARY = "--summary" in argv or os.environ.get("MCR_SUMMARY") == "1"
    argv = [x for x in argv if x != "--summary"]
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)

    def vm_arg(p, default=DEFAULT_VM):
        p.add_argument("--vm", choices=sorted(VMS) + [AUTO], default=default,
                       help="a VM name, or auto (test and clippy only: the VM with room, see choose_vm)")

    def force_arg(p):
        p.add_argument("--force-disk", action="store_true", help="start even when the VM has less free disk than the job's estimate")

    p = sub.add_parser("sync"); vm_arg(p); p.add_argument("rev", nargs="?"); p.set_defaults(f=cmd_sync)
    p = sub.add_parser("verify"); vm_arg(p); force_arg(p); p.add_argument("rev", nargs="?", default="HEAD")
    p.add_argument("--no-clippy", action="store_true")
    p.add_argument("--perf-layer", action="store_true", help="verify.py's performance-layer passes (testpar + clippy)")
    p.add_argument("--export", action="store_true", help="verify.py's vanilla-export check (check_world_export.py)")
    p.add_argument("--release-only", action="store_true", help="verify.py --release-only: release profile only, perf-layer clippy only")
    p.set_defaults(f=cmd_verify)
    def sccache_arg(p):
        p.add_argument("--no-sccache", action="store_true", help="build without the shared compile cache (MCR_NO_SCCACHE=1)")

    p = sub.add_parser("test"); vm_arg(p, AUTO); force_arg(p); sccache_arg(p)
    p.add_argument("--no-goldens", action="store_true", help="the tests read no golden file: any VM will do")
    p.add_argument("--dry-run", action="store_true", help="print the VM choice and the disk checks, start nothing")
    p.set_defaults(f=cmd_test)
    p = sub.add_parser("clippy"); vm_arg(p, AUTO); force_arg(p); sccache_arg(p)
    p.add_argument("-p", "--package", action="append", default=[], metavar="CRATE", help="lint only this crate (repeatable); needs --one-pass")
    p.add_argument("--one-pass", action="store_true", help="ONE pass, the shipped feature set (perf layer) instead of verify's two workspace passes")
    p.add_argument("--dry-run", action="store_true", help="print the VM choice and the disk checks, start nothing")
    p.set_defaults(f=cmd_clippy)
    p = sub.add_parser("sccache"); vm_arg(p); p.add_argument("--zero", action="store_true", help="reset the hit counters first")
    p.set_defaults(f=cmd_sccache)
    p = sub.add_parser("perf"); vm_arg(p, "oracle"); force_arg(p)  # Azure has no PMU (perf stat finds no instructions event)
    p.add_argument("--rev", action="append", default=[], help="a commit: give two for an A (before) / B (after) bench")
    p.add_argument("--rounds", type=int, default=3, help="interleaved rounds per side")
    p.add_argument("--phases", nargs="+", default=None, help="probe phases (perf_probe's names; default crowd busy)")
    p.add_argument("--scene", help="a named phase list (perfbench.SCENES): survey-busy = fly crowd busy tnt, the survey's ~2900-entity busy")
    p.add_argument("--max-load", type=float, help="before each probe run wait (up to 10 min) for the VM's 1-minute load average to drop to this (BENCH-DET)")
    p.add_argument("--no-profile", action="store_true", help="timings only, no perf record")
    p.add_argument("--callgraph", action="store_true", help="profile with frame pointers and perf record -g: inclusive shares + stacks files (perf_stacks.py)")
    p.add_argument("--probe-args", help="extra flags for perf_probe (quoted), e.g. \"--seed 7 --dmd 60\"")
    p.add_argument("--world-out", help="fetch the probe's saved world (phases ... save) to this directory (stress.py builds the client scenarios' worlds with it)")
    p.add_argument("--probe-args-b", help="the same for side B (default: --probe-args); with --rev X --rev X an on/off A/B of one revision")
    p.set_defaults(f=cmd_perf)
    p = sub.add_parser("capture"); vm_arg(p); force_arg(p); p.add_argument("suites", nargs="+")
    p.add_argument("-j", type=int, default=8); p.set_defaults(f=cmd_capture)
    p = sub.add_parser("mutate"); vm_arg(p); force_arg(p); p.add_argument("file"); p.add_argument("--test", action="append", required=True)
    p.add_argument("-n", type=int, default=4); p.add_argument("extra", nargs="*"); p.set_defaults(f=cmd_mutate)
    p = sub.add_parser("status"); vm_arg(p); p.set_defaults(f=cmd_status)
    p = sub.add_parser("clean"); vm_arg(p); p.add_argument("--days", type=int, default=3); p.add_argument("--force", action="store_true", help="allow --days 0/1")
    p.add_argument("--full", action="store_true", help="also remove the verify / clippy target dirs"); p.set_defaults(f=cmd_clean)
    p = sub.add_parser("disk"); vm_arg(p); p.add_argument("job", choices=sorted(DISK_NEED_GB))
    p.add_argument("count", nargs="?", help="mutate: workers (-n); capture: suites, or all"); p.set_defaults(f=cmd_disk)
    p = sub.add_parser("attach"); vm_arg(p); p.add_argument("job"); p.set_defaults(f=cmd_attach)
    p = sub.add_parser("promote"); vm_arg(p); p.add_argument("names", nargs="+", help="worktree directory names (agent-<id>)")
    p.set_defaults(f=cmd_promote)
    p = sub.add_parser("clean-merged"); vm_arg(p); p.set_defaults(f=cmd_clean_merged)
    p = sub.add_parser("clean-agent"); vm_arg(p); p.set_defaults(f=cmd_clean_agent)
    p = sub.add_parser("gc", help="remove idle agent dirs that no lease, process or unpromoted overlay holds (docs/ref/VM-DISK.md)"); vm_arg(p)
    p.add_argument("--target-gb", type=int, default=GC_TARGET_GB, help="stop once this much is free")
    p.add_argument("--dry-run", action="store_true", help="print what would go")
    p.set_defaults(f=cmd_gc)
    p = sub.add_parser("nightly"); vm_arg(p); p.set_defaults(f=cmd_nightly)
    a = ap.parse_args(argv)
    a.args = tail
    if a.vm == AUTO and a.cmd not in ("test", "clippy"):
        ap.error("--vm auto is for test and clippy; name a VM for this command")
    if a.cmd == "mutate" and tail:
        a.extra = list(a.extra) + tail
    return a.f(a)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
