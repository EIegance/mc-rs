#!/usr/bin/env python3
"""The disk budget of the build VMs (docs/ref/VM-DISK.md): the pure parts remote.py and preland.py share.

Three things keep a VM from running out of disk:
  1. Lean targets: every test / clippy / verify / mutate job on a VM builds without debug info (lean_env; the player builds of
     cross_build.py are not touched). A target dir carries a stamp of the settings it was built with; a dir with another
     stamp, or one over the recycle cap, is wiped WHOLE by the job itself before cargo starts (target_prep_sh). Never a
     partial delete: rlibs without their fingerprints gave E0463 / E0460.
  2. Leases: a PC process that owns target dirs on a VM (a `remote.py test` / `clippy` from the VM choice to its end, a
     `preland.py` for its whole run, the gaps between its steps included) keeps a lease file under <mcwt>/leases, touched
     every LEASE_BEAT_S by a daemon thread. The GC never deletes a leased checkout's dirs; a lease whose process died goes
     stale after LEASE_STALE_S by itself.
  3. Admission: a job lease with a VM commits the room its target dir may still grow into (committed_bytes); remote.py
     takes that and the VM's floor off the free disk before it lets the next job in, and a job that does not fit waits.

Nothing here talks to a VM.
"""
import atexit
import contextlib
import hashlib
import json
import os
import re
import threading
import time
from pathlib import Path

import worktree

GB = 1 << 30
LEASE_BEAT_S = 30  # the holder touches its lease this often
LEASE_STALE_S = 180  # a lease not touched for this long belonged to a dead process
LEASE_PRUNE_S = 3600  # ... and its file is removed after this long
FLOOR_GB = 40  # free disk a VM keeps after every admitted job reached its full size (linker temp files, sccache, logs)
REUSE_MAX_GB = 30  # a job that reuses its own target dir needs at most this much of that dir's growth free to start
RECYCLE_GB = 90  # a job wipes its own target dir (whole) before cargo starts when it is over this (MCR_TARGET_RECYCLE_GB)
# What cargo gets on a VM (exported by remote.start_job for LEAN_KINDS). debug 0: a test binary's panic message keeps its
# file:line (that is compiled in, not debug info); only backtrace frames lose their line numbers. With no debug info in the
# graph cargo also strips the std's (strip = "debuginfo" is implied). The 747 test binaries each link the whole workspace
# statically: their debug sections were the bulk of a 100-180 GB target dir. dist is pinned to 1: a config override of
# [profile.release] reaches the profiles that inherit it, and a player build must keep its crash-report line tables.
LEAN_ENV = {
    "CARGO_INCREMENTAL": "0",
    "CARGO_PROFILE_RELEASE_DEBUG": "0",
    "CARGO_PROFILE_CHECKED_DEBUG": "0",
    "CARGO_PROFILE_DEV_DEBUG": "0",
    "CARGO_PROFILE_TEST_DEBUG": "0",
    "CARGO_PROFILE_DIST_DEBUG": "1",
}
LEAN_KINDS = ("test", "verify", "mutate")  # remote.start_job kinds that build lean (clippy runs as a "test" job); not "cross", "perf", "capture"


def lean_env(kind, environ=None):
    """The profile exports of a `kind` job on a VM: LEAN_ENV for the kinds that only compile to test or lint, {} for the rest
    and when MCR_VM_DEBUG=1 on the PC asks for the Cargo.toml profiles (to read a backtrace with line numbers).
    >>> lean_env("test", {})["CARGO_PROFILE_RELEASE_DEBUG"], lean_env("cross", {}), lean_env("test", {"MCR_VM_DEBUG": "1"})
    ('0', {}, {})
    """
    e = os.environ if environ is None else environ
    if kind not in LEAN_KINDS or e.get("MCR_VM_DEBUG") == "1":
        return {}
    return dict(LEAN_ENV)


def profile_sig(env):
    """The stamp of a target dir built with the profile exports `env` (the CARGO_* names only): artifacts of two settings in
    one dir are two copies of everything, so a dir with another stamp is wiped whole (target_prep_sh).
    >>> profile_sig({}), profile_sig(LEAN_ENV) == profile_sig(dict(LEAN_ENV, MCR_X="1")), profile_sig(LEAN_ENV) != profile_sig({})
    ('default', True, True)
    """
    items = sorted((k, v) for k, v in env.items() if k.startswith("CARGO_PROFILE_") or k == "CARGO_INCREMENTAL")
    if not items:
        return "default"
    return "lean-" + hashlib.sha1(";".join(f"{k}={v}" for k, v in items).encode()).hexdigest()[:10]


def recycle_gb(environ=None):
    """The recycle cap in GB (MCR_TARGET_RECYCLE_GB overrides; 0 = never recycle by size).
    >>> recycle_gb({}), recycle_gb({"MCR_TARGET_RECYCLE_GB": "55"}), recycle_gb({"MCR_TARGET_RECYCLE_GB": "x"})
    (90, 55, 90)
    """
    v = (os.environ if environ is None else environ).get("MCR_TARGET_RECYCLE_GB", "")
    return int(v) if v.isdigit() else RECYCLE_GB


# Runs in the job (after SNAP_PREP, before cargo), once per target dir the job builds in. `in_use` is remote.IN_USE_SH's
# (its process list is taken again under the lock). The lock file is per dir (/tmp/mcwt-locks), so two jobs of one checkout that start
# together decide one after the other; the second then finds a fresh stamp, or the first one's cargo in the process list.
# Every exit is 0: SNAP_PREP runs the job under `set -e`.
TARGET_PREP_FN = r"""
mcr_target_prep() {
  local n="$1" d="$HOME/mcwt/$1" why="" kb=0
  mkdir -p "$HOME/mcwt" /tmp/mcwt-locks
  (
    flock 8
    if [ ! -d "$d" ]; then mkdir -p "$d"; echo "$MCR_PROFILE_SIG" > "$d/.mcr-profile"; exit 0; fi
    if [ "$(cat "$d/.mcr-profile" 2>/dev/null || true)" != "$MCR_PROFILE_SIG" ]; then why="built with other profile settings"
    elif [ "${MCR_RECYCLE_GB:-0}" -gt 0 ]; then
      kb=$(nice -n 19 du -sk "$d" 2>/dev/null | cut -f1 || true)
      if [ "${kb:-0}" -gt $(( MCR_RECYCLE_GB * 1048576 )) ]; then why="$(( ${kb:-0} / 1048576 )) GB, over the ${MCR_RECYCLE_GB} GB cap"; fi
    fi
    [ -n "$why" ] || exit 0
    %(in_use)s
    if in_use "$n"; then echo "[remote] $n: $why, but a running process uses it: kept as it is"; exit 0; fi
    rm -rf "$d"; mkdir -p "$d"; echo "$MCR_PROFILE_SIG" > "$d/.mcr-profile"
    echo "[remote] $n: $why: wiped whole (the build refills it from sccache)"
  ) 8>"/tmp/mcwt-locks/prep-$n.lock" || true
}
"""


def target_prep_sh(dirs, sig, cap_gb, in_use_sh):
    """The shell prefix of a job that builds in the target dirs `dirs` (names under ~/mcwt): each is created with the stamp
    `sig`, or wiped whole when its stamp differs or it is over `cap_gb` and no running process uses it.
    >>> s = target_prep_sh(["target-s-a"], "lean-1", 90, "in_use() { false; }")
    >>> 'MCR_PROFILE_SIG=lean-1 MCR_RECYCLE_GB=90' in s, s.rstrip().endswith('mcr_target_prep target-s-a'), "%(" in s
    (True, True, False)
    """
    assert all(re.fullmatch(r"[A-Za-z0-9_.-]+", d) for d in dirs) and re.fullmatch(r"[A-Za-z0-9_.-]+", sig), (dirs, sig)
    return (f"MCR_PROFILE_SIG={sig} MCR_RECYCLE_GB={int(cap_gb)}\n" + TARGET_PREP_FN % {"in_use": in_use_sh.strip()}
            + "".join(f"mcr_target_prep {d}\n" for d in dirs))


# ---------------------------------------------------------------- leases
def snapname(dirname):
    """The VM snapshot name of a checkout directory (remote.snapname_for: one definition).
    >>> snapname("agent-ab12"), snapname("Minecraft Rewrite")
    ('s-agent-ab12', 's-Minecraft_Rewrite')
    """
    return "s-" + re.sub(r"[^A-Za-z0-9_.-]", "_", dirname)[-40:]


def job_leases(leases, name):
    """The live job leases (test / clippy: a queued or running `remote.py` job) of checkout `name`.
    >>> [l["what"] for l in job_leases([{"name": "s-a", "what": "preland"}, {"name": "s-a", "what": "test"}, {"name": "s-b", "what": "clippy"}], "s-a")]
    ['test']
    """
    return [l for l in leases if l["name"] == name and l.get("what") in ("test", "clippy")]


def lease_dir():
    """<mcwt>/leases (MCR_LEASE_DIR overrides: the tests): one dir for every checkout on this PC."""
    return Path(os.environ.get("MCR_LEASE_DIR") or (worktree.WT / "leases"))


def _lease_file(name, what, pid, d=None):
    return (lease_dir() if d is None else Path(d)) / f"{re.sub(r'[^A-Za-z0-9_.-]', '_', name)}~{what}~{pid}.json"


def read_leases(now=None, d=None):
    """The live leases: [{"name" (snapshot name, s-agent-<id>), "what" (test | clippy | preland ...), "vm" (or None), "pid",
    "t" (last beat)}]. A file not touched for LEASE_STALE_S does not count (its process died without the atexit); it is
    removed once LEASE_PRUNE_S old. An unreadable file counts by its name alone: a lease must never vanish on a torn write."""
    d = lease_dir() if d is None else Path(d)
    now = time.time() if now is None else now
    out = []
    try:
        files = sorted(d.glob("*.json"))
    except OSError:
        return out
    for f in files:
        try:
            age = now - f.stat().st_mtime
        except OSError:
            continue
        if age >= LEASE_STALE_S:
            if age >= LEASE_PRUNE_S:
                with contextlib.suppress(OSError):
                    f.unlink()
            continue
        try:
            rec = json.loads(f.read_text(encoding="utf-8"))
            if not isinstance(rec, dict) or not isinstance(rec.get("name"), str):
                raise ValueError
        except (OSError, ValueError):
            parts = f.stem.split("~")
            rec = {"name": parts[0], "what": parts[1] if len(parts) > 1 else "?", "vm": None}
        rec["t"] = now - age
        out.append(rec)
    return out


class Lease:
    """A lease file kept fresh by a daemon thread until release() (or the end of the process: the thread dies with it and the
    file goes stale). `vm` None = the checkout's dirs are protected on every VM, and nothing is committed (preland)."""

    def __init__(self, name, what, vm=None, d=None, beat_s=LEASE_BEAT_S):
        self.name, self.what, self.vm, self.beat_s = name, what, vm, beat_s
        self.path = _lease_file(name, what, os.getpid(), d)
        self._stop = threading.Event()
        self._write()
        self._thread = threading.Thread(target=self._beat, name="vm-lease", daemon=True)
        self._thread.start()
        atexit.register(self.release)

    def _write(self):
        self.path.parent.mkdir(parents=True, exist_ok=True)
        tmp = self.path.with_suffix(".tmp")
        tmp.write_text(json.dumps({"name": self.name, "what": self.what, "vm": self.vm, "pid": os.getpid()}), encoding="utf-8")
        os.replace(tmp, self.path)

    def _beat(self):
        while not self._stop.wait(self.beat_s):
            try:
                os.utime(self.path)
            except OSError:  # removed by hand, or the drive hiccuped: write it again
                with contextlib.suppress(OSError):
                    self._write()

    def release(self):
        self._stop.set()
        with contextlib.suppress(OSError):
            self.path.unlink()

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.release()
        return False


def hold(name, what, vm=None):
    """Takes a lease; None (and one line) when the lease dir cannot be written: a job must not fail for it."""
    try:
        return Lease(name, what, vm)
    except OSError as e:
        print(f"[remote] no lease for {name} ({e}); going on without", flush=True)
        return None


def leased_names(leases):
    """The snapshot names with a live lease. >>> sorted(leased_names([{"name": "s-agent-a"}, {"name": "s-agent-a"}, {"name": "s-b"}]))
    ['s-agent-a', 's-b']"""
    return {l["name"] for l in leases}


def lease_owns(names, d):
    """True when the ~/mcwt dir `d` belongs to a checkout in `names`: its snapshot, its target dir or a target-<name>-* dir.
    >>> [lease_owns({"s-agent-a"}, x) for x in ("s-agent-a", "target-s-agent-a", "target-s-agent-a-clippy-perf", "target-s-agent-ab", "s-agent-ab")]
    [True, True, True, False, False]
    """
    return any(d == n or d == f"target-{n}" or d.startswith(f"target-{n}-") for n in names)


# ---------------------------------------------------------------- the budget
def growth_bytes(name, dirs, full_gb):
    """Bytes the test target dir of checkout `name` may still grow on a VM whose target dir sizes are `dirs`, when a full one
    is `full_gb` (remote.new_target_gb: measured from the biggest live dir there).
    >>> growth_bytes("s-a", {"target-s-a": 10 * GB}, 40) // GB, growth_bytes("s-a", {}, 40) // GB, growth_bytes("s-a", {"target-s-a": 50 * GB}, 40)
    (30, 40, 0)
    """
    return max(0, int(full_gb) * GB - int((dirs or {}).get(f"target-{name}", 0)))


def committed_bytes(leases, vm, dirs, full_gb, exclude=None):
    """Bytes the running jobs of the OTHER checkouts may still take on `vm`: growth_bytes of each checkout with a job lease
    there (a lease that names this VM; a preland lease names none and commits nothing, or two prelands that wait for room
    would hold it back from each other). `exclude` = the asking checkout.
    >>> ls = [{"name": "s-a", "vm": "gcp"}, {"name": "s-a", "vm": "gcp"}, {"name": "s-b", "vm": "ibm"}, {"name": "s-c", "vm": None}, {"name": "s-d", "vm": "gcp"}]
    >>> committed_bytes(ls, "gcp", {"target-s-a": 10 * GB, "target-s-c": GB}, 40) // GB, committed_bytes(ls, "gcp", {}, 40, "s-d") // GB, committed_bytes(ls, "oracle", {}, 40)
    (70, 40, 0)
    """
    names = {l["name"] for l in leases if l.get("vm") == vm and l["name"] != exclude}
    return sum(growth_bytes(n, dirs, full_gb) for n in names)


def reuse_need_bytes(name, dirs, full_gb, need_gb):
    """Bytes a job that reuses its own target dir needs free (after the others' commitments and the floor): the job's own
    estimate, or the dir's growth up to REUSE_MAX_GB when that is more. Before this a reusing job needed 10 GB whatever the
    other dirs were about to do: 8-13 dirs grew from 70 to 180 GB with nothing booked.
    >>> [reuse_need_bytes("s-a", {"target-s-a": h * GB}, 40, 10) // GB for h in (0, 20, 35, 60)]
    [30, 20, 10, 10]
    """
    return max(int(need_gb) * GB, min(growth_bytes(name, dirs, full_gb), REUSE_MAX_GB * GB))


def wait_s(environ=None, default=7200):
    """How long a job waits for room before it gives up (MCR_DISK_WAIT_S; 0 = refuse at once, as before).
    >>> wait_s({}), wait_s({"MCR_DISK_WAIT_S": "0"}), wait_s({"MCR_DISK_WAIT_S": "soon"})
    (7200, 0, 7200)
    """
    v = (os.environ if environ is None else environ).get("MCR_DISK_WAIT_S", "")
    return int(v) if v.isdigit() else default
