#!/usr/bin/env python3
"""
testpar.py - the workspace's tests, built once per profile and run in parallel.

`cargo test` runs its test binaries one after another, and most of ours hold a single long oracle test, so it uses a
few threads of the machine. This builds each profile's test binaries (`cargo test --no-run`), lists every test in them,
and runs each test as its own process (`--exact NAME --test-threads 1`) on a pool: the longest first (timings from the
previous run), never starting one while the free memory is below a reserve. Doc tests run as one more job.

Usage:
  python -I tools/scripts/testpar.py                         profiles checked and release, every test
  python -I tools/scripts/testpar.py --profile release -k oracle_tempt -k oracle_breed
  python -I tools/scripts/testpar.py --root U:/mcwt/verify --target-dir U:/mcwt/target-verify

  --profile P     a cargo profile (repeatable; default: checked, release)
  -j N            concurrent test processes (default: cores - 2)
  -k SUBSTR       only tests whose "binary::test" name contains it (repeatable)
  -p PACKAGE      only these packages (repeatable; default: the workspace)
  --no-doc        skip the doc tests
  --list          print the jobs and exit
  --fail-fast     start no new test after the first failure (mutation testing)
  --repeat N      run every selected test N times (flaky-test hunts: with -k and a high -j it makes the load; each run
                  is its own process and log, named `<test>#<i>`; the timings file is left alone)
  --env K=V       an environment variable for the test processes (repeatable; e.g. MC_HOST_CLOCK_SEED=<n> replays a run)
  --nice          below-normal CPU priority (background runs: verify.py and mutate.py always use it)
  --report FILE   write the JSON report there (default: <target-dir>/testpar/report.json)
  --show-builds   print cargo's "Compiling <crate>" lines (mutate.py uses it to check that a mutant was rebuilt)
  --features F    cargo features for the build (repeatable, e.g. mc-core/perf-layer: the performance layer, PERF.md);
                  without --target-dir they build in <root>/target/features-<names> (no rebuild churn in target/)
  --test-timeout S  hard wall-clock limit per test process in seconds (0 = none); overrides the defaults below
  --by-binary     with -k and no -p: build only the integration test binaries whose NAME contains a -k pattern (plus the
                  unit tests of every lib / bin), instead of all ~500 (linking them is most of a cold build, with a warm
                  compile cache too). A test that matches a -k pattern only by its function name, in a binary whose name
                  does not, is then not built or run; no binary name matching at all falls back to the full build.
                  For iterating on one oracle test (`-k oracle_breed --by-binary`); the land runs everything.

Every test process has a hard limit (a hung live test once held a VM for 16 hours): TEST_TIMEOUT_S per profile, and
LONG_TEST_TIMEOUT_S for the soaks by name. On expiry its whole process tree is killed (its own session and process
group on POSIX, `taskkill /T /F` on Windows), the test fails as `FAIL (timeout)` and its log says so.

Prints one line per finished test, failures with their output's tail, a summary, the slowest tests; exit status 0 when
everything passed. Outputs of every test go to <target-dir>/testpar/<profile>/.
"""
import argparse
import concurrent.futures
import ctypes
import json
import os
import signal
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
RESERVE_MB = 3000  # free physical memory kept before starting another test
# hard wall-clock limit per test process, seconds (a test that runs past it is killed with its process tree)
TEST_TIMEOUT_S = {"release": 600, "checked": 1200}
# the long tests by name (substring of "package/binary::test"): the soaks ~560 s checked, ~520 s release, when run alone;
# the client's mesh_bench tests (level_slice, light_cache, fluid_cache ...) 250-500 s alone, past 600 s under load; the doctests job
# (each doctest is compiled) passed 600 s twice on the gcp VM at load 80-110 (2026-11-08)
LONG_TEST_TIMEOUT_S = [("soak", 2400), ("mesh_bench::", 1500), ("doctests", 1800)]  # (spawnprot: 8 s since its per-tick scans were indexed, T9)


def timeout_for(name, profile, override=None):
    """Seconds one test may run, None for no limit. An explicit --test-timeout (0 = none) wins over everything;
    otherwise the first LONG_TEST_TIMEOUT_S entry that the name contains, otherwise the profile's default.
    >>> timeout_for("mc-client/mc-client::mesh_bench::fluid_cache_meshes_are_identical", "release")
    1500
    >>> timeout_for("mc-core/lib::t", "release")
    600
    """
    if override is not None:
        return override or None
    for sub, secs in LONG_TEST_TIMEOUT_S:
        if sub in name:
            return secs
    return TEST_TIMEOUT_S.get(profile, 600)


def cargo_env():
    env = dict(os.environ)
    # resolved through the worktree junctions: every worktree then compiles registry crates from the same absolute
    # paths, so the shared compile cache below hits across worktrees
    rust = (ROOT / "tools" / "rust").resolve()
    env["RUSTUP_HOME"] = str(rust / "rustup")
    env["CARGO_HOME"] = str(rust / "cargo")
    env["JAVA_HOME"] = str(ROOT / "tools" / "jdk" / "zulu8")
    env["PATH"] = os.pathsep.join([env["CARGO_HOME"] + "/bin", env["JAVA_HOME"] + "/bin", env.get("PATH", "")])
    # sccache (tools/rust/sccache, D189): one compile cache for all worktrees and target dirs; MCR_NO_SCCACHE=1 skips it
    sc = rust / "sccache" / ("sccache.exe" if os.name == "nt" else "sccache")
    if sc.exists() and os.environ.get("MCR_NO_SCCACHE") != "1":
        env["RUSTC_WRAPPER"] = str(sc)
        env.setdefault("SCCACHE_DIR", "U:/mcwt/sccache" if os.name == "nt" else "/tmp/mcwt-sccache")
        env.setdefault("SCCACHE_CACHE_SIZE", "40G")
    return env


def cargo_exe(env):
    p = Path(env["CARGO_HOME"]) / "bin" / ("cargo.exe" if os.name == "nt" else "cargo")
    return str(p) if p.exists() else "cargo"


# --- memory (Windows: psapi / kernel32; elsewhere unknown) ---
class _MemStatus(ctypes.Structure):
    _fields_ = [("dwLength", ctypes.c_ulong), ("dwMemoryLoad", ctypes.c_ulong), ("ullTotalPhys", ctypes.c_ulonglong),
                ("ullAvailPhys", ctypes.c_ulonglong), ("ullTotalPageFile", ctypes.c_ulonglong),
                ("ullAvailPageFile", ctypes.c_ulonglong), ("ullTotalVirtual", ctypes.c_ulonglong),
                ("ullAvailVirtual", ctypes.c_ulonglong), ("ullAvailExtendedVirtual", ctypes.c_ulonglong)]


class _Pmc(ctypes.Structure):
    _fields_ = [("cb", ctypes.c_ulong), ("PageFaultCount", ctypes.c_ulong), ("PeakWorkingSetSize", ctypes.c_size_t),
                ("WorkingSetSize", ctypes.c_size_t), ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
                ("QuotaPagedPoolUsage", ctypes.c_size_t), ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
                ("QuotaNonPagedPoolUsage", ctypes.c_size_t), ("PagefileUsage", ctypes.c_size_t),
                ("PeakPagefileUsage", ctypes.c_size_t)]


def lower_priority():
    """Below-normal CPU priority for this process and everything it starts (Windows children inherit it): background
    verification and mutation runs then yield to the foreground builds and tests of a porter."""
    if os.name == "nt":
        k = ctypes.windll.kernel32
        k.SetPriorityClass(k.GetCurrentProcess(), 0x00004000)
    else:
        try:
            os.nice(10)
        except OSError:
            pass


_SLOT = None

# The ordered slot queue (docs/decisions/pending/compute-efficiency.md item 4). A job that finds every slot busy takes a ticket
# file <lock dir>/q/<class>-<ms>-<pid>; a freed slot goes to the lowest live ticket (smallest class, then the oldest), so a 30 s
# `-k` job no longer waits like a workspace run. Classes: 0 the land's check, 1 `-k` jobs (flake gate, iteration, reruns),
# 2 `-p` subsets, 3 workspace (and every caller that names none). A waiter moves one class up per PROMOTE_S, so no job starves.
CLASS_LAND, CLASS_K, CLASS_P, CLASS_ALL = 0, 1, 2, 3
PROMOTE_S = 1200
TICKET_STALE_S = 12 * 3600  # a ticket this old belongs to a job that is long gone (pid reuse)


def job_class(ks, ps, env=None):
    """The queue class of a run: MCR_HEAVY_CLASS (0-3) when set (land.py sets 0), else 1 with `-k`, 2 with `-p`, 3 for the workspace.
    >>> [job_class(["x"], []), job_class([], ["p"]), job_class([], []), job_class(["x"], [], {"MCR_HEAVY_CLASS": "0"}), job_class([], [], {"MCR_HEAVY_CLASS": "9"})]
    [1, 2, 3, 0, 3]
    """
    e = os.environ if env is None else env
    forced = e.get("MCR_HEAVY_CLASS", "")
    if forced.isdigit() and 0 <= int(forced) <= CLASS_ALL:
        return int(forced)
    return CLASS_K if ks else (CLASS_P if ps else CLASS_ALL)


def default_workers(cls, cpus=None):
    """Default `-j`: cores - 2, but at most K_LANE_J for a `-k` job (class 1).
    >>> [default_workers(3, 16), default_workers(1, 16), default_workers(1, 4), default_workers(3, 2), default_workers(0, 16)]
    [14, 4, 2, 1, 14]
    """
    n = max(1, (cpus or os.cpu_count() or 4) - 2)
    return min(n, K_LANE_J) if cls == CLASS_K else n


def parse_ticket(name):
    """(class, created seconds, pid) of a ticket file name `<class>-<ms>-<pid>`; None for anything else.
    >>> [parse_ticket("1-1700000000123-42"), parse_ticket("x-1-2"), parse_ticket("1-2")]
    [(1, 1700000000.123, 42), None, None]
    """
    parts = name.split("-")
    if len(parts) != 3 or not all(x.isdigit() for x in parts):
        return None
    return int(parts[0]), int(parts[1]) / 1000.0, int(parts[2])


def queue_order(names, now):
    """The tickets in service order: smallest effective class first (class less one per PROMOTE_S waited, never below 0), then the
    oldest, then the lowest pid. Names that are not tickets are dropped.
    >>> now = 100000.0
    >>> a, b, c = "3-%d-1" % ((now - 10) * 1000), "1-%d-2" % ((now - 5) * 1000), "3-%d-3" % ((now - 2500) * 1000)
    >>> queue_order([a, b, c, "junk"], now) == [c, b, a]  # c waited 41 min: class 3 -> 1, and it is older than b
    True
    """
    keyed = []
    for n in names:
        t = parse_ticket(n)
        if t is not None:
            cls, created, pid = t
            keyed.append((max(0, cls - int(max(0.0, now - created) // PROMOTE_S)), created, pid, n))
    return [k[3] for k in sorted(keyed)]


def pid_alive(pid):
    """True when the process exists (a crashed job's ticket must not block the queue)."""
    if os.name == "nt":
        h = ctypes.windll.kernel32.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if h:
            ctypes.windll.kernel32.CloseHandle(h)
        return bool(h)
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except OSError:
        return True  # exists, another user's
    return True


def live_tickets(qdir, now, alive=pid_alive):
    """The ticket names in `qdir` whose process is alive and that are not stale; the dead ones are deleted."""
    out = []
    try:
        names = os.listdir(qdir)
    except OSError:
        return out
    for n in names:
        t = parse_ticket(n)
        if t is None:
            continue
        if now - t[1] > TICKET_STALE_S or not alive(t[2]):
            try:
                os.unlink(os.path.join(qdir, n))
            except OSError:
                pass
            continue
        out.append(n)
    return out


K_LANES = 2  # short-lane locks (k-0, k-1) per machine for `-k` jobs, next to the heavy-N slots and land-0
K_LANE_J = 4  # default `-j` of a `-k` job (a short run does not need 14 workers; two lanes + 2 slots stay below the core count)
LAND_LOCK = "land-0.lock"  # the land's dedicated lane: one class-0 job at a time, outside the heavy-N slots (older testpar copies never see it)


LEASE_TTL_S = 1800  # a queued job whose lease file is older than this has lost its follower (remote.py polls renew it every ~10 s)


def queue_lease_expired(path, now, ttl=LEASE_TTL_S):
    """True when the lease file `path` (MCR_JOB_LEASE, touched by remote.py's polls) exists and is older than `ttl`; False for no
    lease (a local run, an older remote.py) or an unreadable one. Only a job still waiting for a slot checks it: a started run is
    never killed by it.
    >>> import tempfile; d = tempfile.mkdtemp(); p = os.path.join(d, "lease"); open(p, "w").close(); m = os.path.getmtime(p)
    >>> [queue_lease_expired(p, m + 10), queue_lease_expired(p, m + LEASE_TTL_S + 1), queue_lease_expired(p + "x", m + 9999), queue_lease_expired("", m + 9999)]
    [False, True, False, False]
    """
    try:
        return bool(path) and now - os.path.getmtime(path) > ttl
    except OSError:
        return False


def _queue_wait(poll):
    """One poll sleep of a job waiting for a slot; a job whose follower is gone (stale MCR_JOB_LEASE) exits instead of queueing
    forever and building a target dir nobody reads (2026-11-12: ghost jobs of finished agents filled the VM disk)."""
    if queue_lease_expired(os.environ.get("MCR_JOB_LEASE", ""), time.time()):
        print(f"[heavy] no follower polled this job for {LEASE_TTL_S // 60} min while it waited for a slot: giving up (not started)", flush=True)
        raise SystemExit(75)
    time.sleep(poll)


def _try_slots(d, n, names=None):
    """The open lock file of the first free slot among `n` (flock, nonblocking), or None. `names` replaces the heavy-<i>.lock
    files (the land lane passes [LAND_LOCK])."""
    for i in range(n):
        try:
            f = open(d / (names[i] if names else f"heavy-{i}.lock"), "a+")
        except OSError:
            continue  # a share hiccup on the lock dir (Windows): this slot counts as busy, the caller polls again
        try:
            if os.name == "nt":
                import msvcrt
                f.seek(0)
                msvcrt.locking(f.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
            f.slot_index = i
            return f
        except OSError:
            f.close()
    return None


def heavy_slot(slots=None, cls=CLASS_ALL, poll=5.0):
    """Takes one of a few machine-wide slots for a whole-suite run (testpar, verify, mutate), so parallel agents queue
    their full runs instead of all compiling and testing on every core at once. Held until the process exits (an OS
    file lock, released even on a crash). MCR_HEAVY_SLOTS sets the count (default 2); MCR_NO_HEAVY_LOCK=1 skips it
    (mutate.py's per-mutant children: the mutate run holds one slot for all of them). Waiting jobs are served in
    queue_order (class `cls`, see the ticket queue above); with nobody waiting a free slot is taken at once.
    Class 0 (the land, MCR_HEAVY_CLASS=0) does not compete for the heavy-N slots at all: it takes the dedicated lock land-0.lock
    (one land job at a time), so agent jobs, whatever version of this file they run, can never starve a land. The land job
    still runs next to the agents' slots; its CPU use stays bounded by CARGO_BUILD_JOBS of the job."""
    global _SLOT
    if _SLOT is not None or os.environ.get("MCR_NO_HEAVY_LOCK") == "1":
        return
    n = slots or int(os.environ.get("MCR_HEAVY_SLOTS", "2"))
    d = Path(os.environ.get("MCR_LOCK_DIR", "U:/mcwt/locks" if os.name == "nt" else "/tmp/mcwt-locks"))
    d.mkdir(parents=True, exist_ok=True)
    if cls == CLASS_LAND:
        waited = False
        while True:
            f = _try_slots(d, 1, [LAND_LOCK])
            if f is not None:
                _SLOT = f
                if waited:
                    print("[heavy] got the land lane", flush=True)
                return
            if not waited:
                print("[heavy] another land job holds the land lane (land-0); waiting (class 0)", flush=True)
                waited = True
            time.sleep(poll)
    if cls == CLASS_K and os.environ.get("MCR_NO_K_LANE") != "1":
        # the short lane: a `-k` job takes k-0 / k-1 (MCR_K_LANES, default 2) and never queues behind a full run; with both busy it
        # may still take a free heavy slot, and keeps polling both (older testpar copies only know the heavy slots: they still work)
        waited = False
        while True:
            f = _try_slots(d, int(os.environ.get("MCR_K_LANES", str(K_LANES))), [f"k-{i}.lock" for i in range(8)]) \
                or _try_slots(d, n)
            if f is not None:
                _SLOT = f
                if waited:
                    print("[heavy] got a short lane (-k job)", flush=True)
                return
            if not waited:
                print("[heavy] both short lanes (k-0, k-1) and all heavy slots busy; waiting (class 1)", flush=True)
                waited = True
            _queue_wait(poll)
    qd = d / "q"
    mine = None  # my ticket's name once I wait
    waited = False
    try:
        while True:
            now = time.time()
            order = queue_order(live_tickets(qd, now), now)
            if mine is None and order:  # others wait: queue behind them (or ahead of them by class)
                mine = _take_ticket(qd, cls, now)
                order = queue_order(live_tickets(qd, now), now)
            if mine is None or (order and order[0] == mine):  # nobody ahead of me
                f = _try_slots(d, n)
                if f is not None:
                    _SLOT = f
                    if waited:
                        print(f"[heavy] got slot {f.slot_index}", flush=True)
                    return
            if mine is None:
                mine = _take_ticket(qd, cls, now)
                order = queue_order(live_tickets(qd, now), now)
            if not waited:
                print(f"[heavy] all {n} slots busy (other full runs); waiting (class {cls})", flush=True)
                waited = True
            _queue_wait(poll)
    finally:
        if mine is not None:
            try:
                os.unlink(qd / mine)
            except OSError:
                pass


def _take_ticket(qd, cls, now):
    """Creates this process's ticket file in `qd` and returns its name (None when the directory cannot be written)."""
    name = f"{cls}-{int(now * 1000)}-{os.getpid()}"
    for attempt in range(5):  # a busy share must not crash a queued job: retry, then wait without a ticket (polled again)
        try:
            qd.mkdir(parents=True, exist_ok=True)
            (qd / name).write_text("", encoding="utf-8")
            return name
        except OSError:
            time.sleep(0.2 * (attempt + 1))
    return None


def free_mb():
    if os.name != "nt":
        # Linux: MemAvailable (elsewhere unknown: never wait)
        try:
            with open("/proc/meminfo") as f:
                for line in f:
                    if line.startswith("MemAvailable:"):
                        return int(line.split()[1]) // 1024
        except (OSError, ValueError):
            pass
        return 1 << 30
    m = _MemStatus()
    m.dwLength = ctypes.sizeof(m)
    ctypes.windll.kernel32.GlobalMemoryStatusEx(ctypes.byref(m))
    return m.ullAvailPhys // (1 << 20)


def kill_tree(proc):
    """Kills proc and what it started. POSIX: its process group (run_limited starts it in a session of its own; the
    leader is not reaped yet, so the group id is still ours). Windows: taskkill /T /F."""
    if os.name == "nt":
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(proc.pid)], capture_output=True)
        return
    try:
        os.killpg(proc.pid, signal.SIGKILL)
    except OSError:
        pass  # already gone


def run_limited(cmd, cwd, env, log, timeout=None):
    """Runs cmd with stdout and stderr in the open file `log`; returns (exit code, peak memory MB, timed out).
    timeout: seconds, None for no limit. On expiry the process tree is killed and the log says so.
    POSIX: wait4's rusage (ru_maxrss, KB on Linux). The timer kills under `lock` and only while `done` is unset; the
    POSIX wait uses WNOWAIT so the leader stays unreaped (its group id is valid) until the timer is cancelled."""
    posix = os.name != "nt"
    proc = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=log, stderr=subprocess.STDOUT, start_new_session=posix)
    state = {"done": False, "fired": False}
    lock = threading.Lock()

    def expire():
        with lock:
            if not state["done"]:
                state["fired"] = True
                kill_tree(proc)

    timer = threading.Timer(timeout, expire) if timeout else None
    if timer:
        timer.daemon = True
        timer.start()
    try:
        if not posix:
            proc.wait()
        elif timer:
            os.waitid(os.P_PID, proc.pid, os.WEXITED | os.WNOWAIT)
    finally:
        with lock:
            state["done"] = True
        if timer:
            timer.cancel()
    if posix:
        _, status, ru = os.wait4(proc.pid, 0)
        proc.returncode = os.waitstatus_to_exitcode(status)
        peak = ru.ru_maxrss // 1024
    else:
        peak = peak_mb(proc)
    if state["fired"]:
        log.write(f"\n[testpar] TIMEOUT after {timeout:g} s: the test's process tree was killed\n")
    return proc.returncode, peak, state["fired"]


def peak_mb(proc):
    if os.name != "nt":
        return 0
    c = _Pmc()
    c.cb = ctypes.sizeof(c)
    if ctypes.windll.psapi.GetProcessMemoryInfo(ctypes.c_void_p(int(proc._handle)), ctypes.byref(c), c.cb):
        return c.PeakWorkingSetSize // (1 << 20)
    return 0


def narrow_targets(names, patterns):
    """The integration test target names (of `names`) a -k pattern selects by binary name: the pattern's part before
    "::" must be a substring of the name. >>> narrow_targets(["oracle_breed", "oracle_attack", "common"], ["oracle_breed::x"])
    ['oracle_breed']"""
    return sorted(n for n in names if any(p.split("::")[0] in n for p in patterns))


def test_target_names(root, env):
    """The names of the workspace's integration test targets (cargo metadata, no dependencies)."""
    p = subprocess.run([cargo_exe(env), "metadata", "--no-deps", "--format-version", "1"], cwd=root, env=env,
                       capture_output=True, text=True, encoding="utf-8", errors="replace")
    if p.returncode != 0:
        return []
    return sorted({t["name"] for pkg in json.loads(p.stdout)["packages"] for t in pkg["targets"] if "test" in t["kind"]})


def build(profile, root, target_dir, packages, env, show_builds=False, features=(), only_tests=None):
    """`cargo test --no-run` for the profile: the test executables (package, target, kind, exe, manifest dir).
    show_builds: cargo's "Compiling <crate>" lines are printed (mutate.py checks which crates a mutant rebuilt).
    only_tests: integration test target names; the build is then these plus the lib / bin unit tests (--by-binary)."""
    cmd = [cargo_exe(env), "test", "--profile", profile, "--no-run", "--message-format=json-render-diagnostics"]
    cmd += [x for p in packages for x in ("-p", p)] if packages else ["--workspace"]
    if only_tests:
        cmd += ["--lib", "--bins"] + [x for n in only_tests for x in ("--test", n)]
    if target_dir:
        cmd += ["--target-dir", str(target_dir)]
    if features:
        cmd += ["--features", ",".join(features)]
    t0 = time.time()
    proc = subprocess.run(cmd, cwd=root, env=env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
                          encoding="utf-8", errors="replace")
    exes = []
    for line in proc.stdout.splitlines():
        if not line.startswith("{"):
            continue
        m = json.loads(line)
        if m.get("reason") == "compiler-artifact" and m.get("executable") and m.get("profile", {}).get("test"):
            pid = m["package_id"]
            # "path+file:///.../mc-core#0.1.0" (new cargo) or "mc-core 0.1.0 (path+file:///...)" (old)
            pkg = pid.split(" ")[0] if " " in pid else pid.split("#")[0].rsplit("/", 1)[-1].split("@")[0]
            exes.append({"package": pkg, "target": m["target"]["name"], "kind": m["target"]["kind"][0],
                         "exe": m["executable"], "dir": str(Path(m["manifest_path"]).parent)})
        elif m.get("reason") == "compiler-message":
            rendered = m.get("message", {}).get("rendered")
            if rendered and m["message"].get("level") == "error":
                sys.stderr.write(rendered)
    if show_builds:
        for line in proc.stderr.splitlines():
            if "Compiling " in line:
                print(line.strip(), flush=True)
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr[-4000:])
        raise SystemExit(f"[testpar] build of profile {profile} failed")
    print(f"[testpar] built {profile}: {len(exes)} test binaries in {time.time() - t0:.0f}s", flush=True)
    return exes


def list_tests(exe, env):
    out = subprocess.run([exe["exe"], "--list", "--format", "terse"], cwd=exe["dir"], env=env, capture_output=True,
                         text=True, encoding="utf-8", errors="replace").stdout
    return [l[: -len(": test")] for l in out.splitlines() if l.endswith(": test")]


def main(argv):
    ap = argparse.ArgumentParser()
    ap.add_argument("--profile", action="append")
    ap.add_argument("-j", type=int, default=None, help="test workers (default: cores - 2; 4 for a -k job, see default_workers)")
    ap.add_argument("-k", action="append", default=[])
    ap.add_argument("-p", action="append", default=[])
    ap.add_argument("--root", default=str(ROOT))
    ap.add_argument("--target-dir")
    ap.add_argument("--no-doc", action="store_true")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--fail-fast", action="store_true")
    ap.add_argument("--nice", action="store_true")
    ap.add_argument("--repeat", type=int, default=1)
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--report")
    ap.add_argument("--features", action="append", default=[])
    ap.add_argument("--show-builds", action="store_true", help="print cargo's Compiling lines (mutate.py)")
    ap.add_argument("--test-timeout", type=float, help="hard limit per test process, seconds (0 = none)")
    ap.add_argument("--by-binary", action="store_true", help="with -k and no -p: build only the test binaries named like a -k pattern")
    a = ap.parse_args(argv)
    if a.nice:
        lower_priority()
    cls = job_class(a.k, a.p)
    if a.j is None:
        a.j = default_workers(cls)
    if cls == CLASS_ALL and not a.nice and os.name != "nt":
        try:  # workspace-size runs yield to the short jobs (-k, clippy) at load 60: CFS weight about 3:1 (item 6)
            os.nice(5)
        except OSError:
            pass
    if not a.list:
        heavy_slot(cls=cls)
    profiles = a.profile or ["checked", "release"]
    root = Path(a.root)
    if a.features and not a.target_dir:
        a.target_dir = str(root / "target" / ("features-" + "-".join(f.replace("/", "_") for f in sorted(a.features))))
    target = Path(a.target_dir) if a.target_dir else root / "target"
    env = cargo_env()
    for kv in a.env:
        k, _, v = kv.partition("=")
        env[k] = v
    out_root = target / "testpar"
    out_root.mkdir(parents=True, exist_ok=True)
    timing_file = out_root / "timings.json"
    try:
        timings = json.loads(timing_file.read_text())
    except (OSError, ValueError):
        timings = {}

    t_start = time.time()
    jobs = []
    only = None
    if a.by_binary and a.k and not a.p and not a.list:
        only = narrow_targets(test_target_names(root, env), a.k)
        print(f"[testpar] --by-binary: {', '.join(only) if only else 'no test binary is named like ' + ', '.join(a.k) + ' (full build)'}", flush=True)
    for prof in profiles:
        exes = build(prof, root, a.target_dir, a.p, env, a.show_builds, a.features, only)
        (out_root / prof).mkdir(parents=True, exist_ok=True)
        for exe in exes:
            for name in list_tests(exe, env):
                full = f"{exe['package']}/{exe['target']}::{name}"
                if a.k and not any(k in full for k in a.k):
                    continue
                jobs.append({"profile": prof, "name": full, "exe": exe, "test": name})
        if not a.no_doc and not a.k:
            jobs.append({"profile": prof, "name": f"doctests ({prof})", "doc": True})
    if a.repeat > 1:
        jobs = [dict(j, name=f"{j['name']}#{i}") for i in range(a.repeat) for j in jobs]
    t_built = time.time()
    key = lambda j: f"{j['profile']}:{j['name']}"  # noqa: E731
    # longest first (unknown ones count as long: they may be new oracle tests)
    jobs.sort(key=lambda j: -timings.get(key(j), {}).get("secs", 60.0))
    if a.list:
        for j in jobs:
            print(j["profile"], j["name"], timings.get(key(j), {}).get("secs", "?"))
        return 0
    print(f"[testpar] {len(jobs)} jobs on {a.j} workers", flush=True)

    lock = threading.Lock()
    results = []

    stop = []

    def run(j):
        if stop:
            return None
        # memory: wait while the machine is short, for at most a minute
        need = timings.get(key(j), {}).get("peak_mb", 500)
        for _ in range(120):
            if free_mb() > RESERVE_MB + need:
                break
            time.sleep(0.5)
        log = out_root / j["profile"] / (j["name"].replace("/", "_").replace("::", "__").replace(" ", "_") + ".log")
        limit = timeout_for(j["name"], j["profile"], a.test_timeout)
        t0 = time.time()
        with open(log, "w", encoding="utf-8", errors="replace") as f:
            if j.get("doc"):
                cmd = [cargo_exe(env), "test", "--profile", j["profile"], "--doc"]
                cmd += [x for p in a.p for x in ("-p", p)] if a.p else ["--workspace"]
                if a.target_dir:
                    cmd += ["--target-dir", a.target_dir]
                if a.features:
                    cmd += ["--features", ",".join(a.features)]
                cwd = root
            else:
                cmd = [j["exe"]["exe"], "--exact", j["test"], "--test-threads", "1", "--nocapture"]
                cwd = j["exe"]["dir"]
            rc, peak, timed_out = run_limited(cmd, cwd, env, f, limit)
        secs = time.time() - t0
        ok = rc == 0 and not timed_out
        status = "ok" if ok else ("FAIL (timeout)" if timed_out else "FAIL")
        r = {"profile": j["profile"], "name": j["name"], "ok": ok, "secs": round(secs, 2), "peak_mb": peak,
             "log": str(log), "timeout": timed_out, "limit_s": limit}
        with lock:
            if not ok and a.fail_fast:
                stop.append(r)
            results.append(r)
            print(f"[testpar] {status:<14} {secs:7.1f}s {peak:6d}MB  {j['profile']:8} {j['name']}", flush=True)
        return r

    with concurrent.futures.ThreadPoolExecutor(a.j) as ex:
        list(ex.map(run, jobs))
    t_end = time.time()

    if a.repeat == 1:
        for r in results:
            timings[f"{r['profile']}:{r['name']}"] = {"secs": r["secs"], "peak_mb": r["peak_mb"]}
        timing_file.write_text(json.dumps(timings, indent=1, sort_keys=True))
    failed = [r for r in results if not r["ok"]]
    for r in failed:
        tail = Path(r["log"]).read_text(encoding="utf-8", errors="replace").splitlines()[-40:]
        print(f"\n=== FAILED {r['profile']} {r['name']} ({r['log']})")
        print("\n".join(tail))
    report = {"profiles": profiles, "passed": len(results) - len(failed), "failed": len(failed),
              "build_secs": round(t_built - t_start), "test_secs": round(t_end - t_built),
              "cpu_secs": round(sum(r["secs"] for r in results)), "failures": [r["name"] for r in failed],
              "timeouts": [r["name"] for r in results if r["timeout"]],
              "results": sorted(results, key=lambda r: -r["secs"])}
    if report["timeouts"]:
        print(f"[testpar] {len(report['timeouts'])} killed at their time limit: {', '.join(report['timeouts'])}")
    rp = Path(a.report) if a.report else out_root / "report.json"
    rp.write_text(json.dumps(report, indent=1))
    print("\n[testpar] slowest:")
    for r in report["results"][:8]:
        print(f"    {r['secs']:7.1f}s {r['peak_mb']:6d}MB  {r['profile']:8} {r['name']}")
    print(f"[testpar] {report['passed']} passed, {report['failed']} failed; build {report['build_secs']}s, tests "
          f"{report['test_secs']}s wall / {report['cpu_secs']}s summed; report {rp}")
    return 0 if not failed else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
