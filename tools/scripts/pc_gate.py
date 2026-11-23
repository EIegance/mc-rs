"""The PC game gate (user 2026-11-17: several agents ran 3+ mc-client.exe and local mc_serve.exe servers at once and the PC overheated).

Every game process an agent script starts on the user's PC (client windows, local servers, bots, benches) goes through `bgproc`
(`popen_background`, `run_background`, `call_background`, `popen_game`, `run_game`, `call_game`), which uses this module:

  1. At most MCR_PC_GAME_SLOTS (default 3, user 2026-11-19) agent game sessions at a time, machine-wide. A holder is a lock file
     `U:/mcwt/locks/pc-game.lock` (slot 0) or `pc-game-1.lock`, `pc-game-2.lock` ... ({pid, cmd, since[, bench]}); the others wait in
     a FIFO queue (`pc-game.q/`) and log who holds a slot. A lock whose pid is dead (or whose heartbeat is older than
     MCR_PC_STALE_SECS, default 600) is taken over. A session is the script process: the lock is held while any game process the
     script started is alive (refcounted, re-entrant: a client plus its server, `-j 4` scene runs and child scripts inherit it through
     MCR_PC_GAME_HOLDER). MCR_PC_GATE_TIMEOUT (default 14400 s) ends the wait with a TimeoutError.
     The thermal rule is kept with 3 slots: every session is pinned to the SAME highest-half cores (item 3) at BELOW_NORMAL priority,
     so all sessions TOGETHER stay inside half the machine; a third session only shares those cores, it never adds CPU.
  1b. BENCHMARKS are EXCLUSIVE. A session marked as a benchmark (MCR_PC_BENCH=1 in its environment, `bench=True` on a bgproc / pc_gate
     launch, `bgproc.mark_bench()` at the top of a bench script, or `pc_gate.py run --bench -- <cmd>`) waits until NO other session
     holds a slot, then holds ALL the slots while it runs (so no screenshot run disturbs its numbers); normal sessions wait while it
     runs. The queue is FIFO for both kinds: a queued bench blocks every normal taker that arrives after it (no starvation), and a
     normal taker ahead of it is served first. Old gate code (default 1 slot = slot 0 only, other agents' worktrees) shares the
     lock files safely: it sees a bench's slot 0 as held, it takes slot 0 when no bench waits ahead of it (the new code fills the
     high slots first so slot 0 stays for it), and it honours the same queue positions.
  2. BELOW_NORMAL priority class for the game process (children inherit it: a client's local server too).
  3. CPU cap: an affinity mask of MCR_PC_CPU_FRACTION (default 0.5) of the allowed logical cores (the HIGHEST ones: core 0 keeps taking
     the OS interrupts and the user's own work). MCR_PC_FULL_CPU=1 opts out of the mask (priority and the lock stay). A benchmark that
     measures CPU must run its A and B arms with the SAME setting (the line logged at each launch shows it).
  4. Only the processes this module launched are ever touched (`apply` refuses any other pid): the launcher, the user's own game and
     their installed build's mc_serve are never affected.

  5. LOW POWER (user 2026-11-23: LOD tests / screenshots are CPU heavy, especially overnight; slower is fine), ON by default for every gated
     session. On top of items 2 and 3 it (a) marks the game process EcoQoS (SetProcessInformation ProcessPowerThrottling, EXECUTION_SPEED: the
     scheduler runs it on efficient cores / low clocks; per process, no admin, never a system or power-plan setting; skipped where the call does
     not exist), (b) pins it to MCR_PC_LOW_POWER_CORES (default 4) logical cores (the highest ones; the lower of that and the fraction of item 3),
     (c) hands the child environment caps (setdefault, a caller's own value wins): MC_LOD_MESH_THREADS, MC_LOD_SEED_THREADS, MC_PERF_WORKERS =
     MCR_PC_LOW_POWER_THREADS (default 2) and MC_BG_FPS = MCR_PC_LOW_POWER_FPS (default 30: the client's unfocused-window frame cap, which every
     test window is), plus MCR_PC_POWER=low. `--full-power` (`pc_gate.py run --full-power`) or MCR_PC_FULL_POWER=1 (`bgproc.mark_bench(full_power=True)`)
     restores items 1 to 4 exactly (MCR_PC_POWER=full): a bench that measures frame time must run it and say so (the launch line shows the mode).
     Normal play (launcher, play.bat) never goes through this module.

Off Windows the gate is off unless MCR_PC_GATE=1 (the VMs are not the user's PC); MCR_PC_GATE=0 turns it off everywhere. Logging goes to
stderr, lines start with `[pc-gate]`. `python -I tools/scripts/pc_gate.py status` shows the holders and the queue.
"""
import atexit
import json
import os
import subprocess
import sys
import threading
import time
from pathlib import Path

BELOW_NORMAL = 0x00004000  # BELOW_NORMAL_PRIORITY_CLASS (also the CreateProcess flag)
HOLDER_ENV = "MCR_PC_GAME_HOLDER"
DEFAULT_LOCK_DIR = "U:/mcwt/locks"
DEFAULT_TIMEOUT = 4 * 3600
DEFAULT_SLOTS = 3
HEARTBEAT = 30.0

_OWN = set()  # the pids this process launched through the gate (the only ones `apply` touches)
_OWN_LOCK = threading.Lock()


def log(msg):
    print(f"[pc-gate] {msg}", file=sys.stderr, flush=True)


# ---------------------------------------------------------------------------------------------------------------- settings

def enabled():
    v = os.environ.get("MCR_PC_GATE")
    if v is not None:
        return v != "0"
    return os.name == "nt"


def lock_dir():
    return Path(os.environ.get("MCR_PC_LOCK_DIR") or DEFAULT_LOCK_DIR)


def slots():
    try:
        return max(1, int(os.environ.get("MCR_PC_GAME_SLOTS", str(DEFAULT_SLOTS))))
    except ValueError:
        return DEFAULT_SLOTS


def bench_env(env=None):
    """True when `env` (default: this process's environment) marks a benchmark session (MCR_PC_BENCH=1)."""
    v = (os.environ if env is None else env).get("MCR_PC_BENCH", "0")
    return v not in ("", "0")


def _float_env(name, default):
    try:
        return float(os.environ.get(name, default))
    except ValueError:
        return float(default)


def cpu_fraction():
    f = _float_env("MCR_PC_CPU_FRACTION", 0.5)
    return f if 0.0 < f <= 1.0 else 0.5


def full_cpu():
    return os.environ.get("MCR_PC_FULL_CPU", "0") not in ("", "0")


def low_power():
    """Low-power mode (item 5): on unless MCR_PC_FULL_POWER=1 (or MCR_PC_LOW_POWER=0)."""
    if os.environ.get("MCR_PC_FULL_POWER", "0") not in ("", "0"):
        return False
    return os.environ.get("MCR_PC_LOW_POWER", "1") not in ("", "0")


def _int_env(name, default, lo=1, hi=1024):
    try:
        return max(lo, min(hi, int(os.environ.get(name, str(default)))))
    except ValueError:
        return default


def low_power_cores():
    return _int_env("MCR_PC_LOW_POWER_CORES", 4)


def low_power_env(env=None):
    """`env` (default: this process's) plus the low-power caps the client reads (setdefault: a value the caller set wins) and the power-mode marker.
    Unchanged (a copy) when the gate is off."""
    out = dict(os.environ if env is None else env)
    if not enabled():
        return out
    if not low_power():
        out["MCR_PC_POWER"] = "full"
        return out
    t, fps = str(_int_env("MCR_PC_LOW_POWER_THREADS", 2)), str(_int_env("MCR_PC_LOW_POWER_FPS", 30, 1, 60))
    for k, v in (("MC_LOD_MESH_THREADS", t), ("MC_LOD_SEED_THREADS", t), ("MC_PERF_WORKERS", t), ("MC_BG_FPS", fps)):
        out.setdefault(k, v)
    out["MCR_PC_POWER"] = "low"
    return out


# ------------------------------------------------------------------------------------------------------------ cpu / priority

def cpu_mask(allowed, fraction):
    """The affinity mask for `fraction` of the cores in `allowed` (a bit mask): the highest round(n * fraction) (at least one).
    None when that is every allowed core (nothing to restrict)."""
    bits = [i for i in range(allowed.bit_length()) if allowed >> i & 1]
    if not bits:
        return None
    k = max(1, min(len(bits), int(round(len(bits) * fraction))))
    if k >= len(bits):
        return None
    mask = 0
    for i in bits[-k:]:
        mask |= 1 << i
    return mask


def cpu_mask_n(allowed, n):
    """The affinity mask for the highest `n` cores of `allowed` (at least one); None when that is every allowed core."""
    bits = [i for i in range(allowed.bit_length()) if allowed >> i & 1]
    if not bits:
        return None
    k = max(1, min(len(bits), n))
    if k >= len(bits):
        return None
    mask = 0
    for i in bits[-k:]:
        mask |= 1 << i
    return mask


class Policy:
    def __init__(self, on, mask, ncpu, allowed, eco=False):
        self.on, self.mask, self.ncpu, self.allowed, self.eco = on, mask, ncpu, allowed, eco

    def describe(self):
        if not self.on:
            return "gate off"
        cap = f"affinity 0x{self.mask:X} ({bin(self.mask).count('1')} of {self.ncpu} cpus, fraction {cpu_fraction():g})" if self.mask \
            else ("all cpus (MCR_PC_FULL_CPU=1)" if full_cpu() else f"all {self.ncpu} cpus")
        mode = ", LOW POWER (EcoQoS, caps)" if self.eco else ", full power"
        return f"priority below-normal, {cap}{mode}"


def _allowed_mask():
    """The affinity mask this process may use (what the launched child inherits), capped to one processor group (64)."""
    if os.name == "nt":
        try:
            import ctypes
            k = ctypes.WinDLL("kernel32", use_last_error=True)
            proc, system = ctypes.c_size_t(), ctypes.c_size_t()
            k.GetCurrentProcess.restype = ctypes.c_void_p
            if k.GetProcessAffinityMask(ctypes.c_void_p(k.GetCurrentProcess()), ctypes.byref(proc), ctypes.byref(system)) and proc.value:
                return int(proc.value)
        except Exception:
            pass
    n = min(os.cpu_count() or 1, 64)
    return (1 << n) - 1


def policy():
    if not enabled():
        return Policy(False, None, 0, 0)
    allowed = _allowed_mask()
    ncpu = bin(allowed).count("1")
    eco = low_power()
    if full_cpu():
        mask = None
    elif eco:
        # the lower of the fraction's core count and the low-power count, taken from the highest cores
        n = min(low_power_cores(), max(1, int(round(ncpu * cpu_fraction()))))
        mask = cpu_mask_n(allowed, n)
    else:
        mask = cpu_mask(allowed, cpu_fraction())
    return Policy(True, mask, ncpu, allowed, eco)


def _win_eco(k, h):
    """EcoQoS for the process behind `h`: SetProcessInformation(ProcessPowerThrottling, EXECUTION_SPEED on). Returns False when the API does not exist
    (Windows older than 8 / 1709) or the call fails: the caller goes on without it."""
    import ctypes
    from ctypes import wintypes
    fn = getattr(k, "SetProcessInformation", None)
    if fn is None:
        return False

    class State(ctypes.Structure):
        _fields_ = [("Version", wintypes.ULONG), ("ControlMask", wintypes.ULONG), ("StateMask", wintypes.ULONG)]

    st = State(1, 1, 1)  # PROCESS_POWER_THROTTLING_CURRENT_VERSION, ..._EXECUTION_SPEED control + state
    fn.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
    fn.restype = wintypes.BOOL
    return bool(fn(h, 4, ctypes.byref(st), ctypes.sizeof(st)))  # 4 = ProcessPowerThrottling


def _win_apply(pid, priority, mask, eco=False):
    import ctypes
    from ctypes import wintypes
    k = ctypes.WinDLL("kernel32", use_last_error=True)
    k.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    k.OpenProcess.restype = wintypes.HANDLE
    k.SetPriorityClass.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    k.SetProcessAffinityMask.argtypes = [wintypes.HANDLE, ctypes.c_size_t]
    k.CloseHandle.argtypes = [wintypes.HANDLE]
    h = k.OpenProcess(0x0200 | 0x1000, False, pid)  # PROCESS_SET_INFORMATION | PROCESS_QUERY_LIMITED_INFORMATION
    if not h:
        raise OSError(f"OpenProcess({pid}) failed ({ctypes.get_last_error()})")
    try:
        if priority is not None and not k.SetPriorityClass(h, priority):
            raise OSError(f"SetPriorityClass({pid}) failed ({ctypes.get_last_error()})")
        if mask is not None and not k.SetProcessAffinityMask(h, mask):
            raise OSError(f"SetProcessAffinityMask({pid}) failed ({ctypes.get_last_error()})")
        if eco:
            try:
                if not _win_eco(k, h):
                    log(f"EcoQoS not applied to pid {pid} (API missing or refused); priority and affinity are")
            except Exception as e:
                log(f"EcoQoS not applied to pid {pid}: {e}")
    finally:
        k.CloseHandle(h)


def _set_priority_and_affinity(pid, priority, mask, eco=False):
    """The one place that changes a process (patched by the tests). `eco`: EcoQoS too (Windows only; elsewhere skipped). Off Windows: nice only."""
    if os.name == "nt":
        _win_apply(pid, priority, mask, eco)
    else:
        if priority is not None:
            os.setpriority(os.PRIO_PROCESS, pid, 10)
        if mask is not None and hasattr(os, "sched_setaffinity"):
            os.sched_setaffinity(pid, [i for i in range(mask.bit_length()) if mask >> i & 1])


def register_own(pid):
    with _OWN_LOCK:
        _OWN.add(pid)


def apply(pid, pol=None, name=""):
    """Below-normal priority and the CPU mask for a process this module launched. Any other pid is refused (returns False)."""
    pol = policy() if pol is None else pol
    if not pol.on:
        return False
    with _OWN_LOCK:
        own = pid in _OWN
    if not own:
        log(f"refused: pid {pid} was not started by the gate (never touching other processes)")
        return False
    try:
        if pol.eco:
            _set_priority_and_affinity(pid, BELOW_NORMAL, pol.mask, eco=True)
        else:
            _set_priority_and_affinity(pid, BELOW_NORMAL, pol.mask)
    except Exception as e:  # a process that already ended, no rights: the run goes on, loudly
        log(f"could not apply the limits to pid {pid}: {e}")
        return False
    log(f"pid {pid} {name}: {pol.describe()}")
    return True


def creation_flags(flags=0):
    """`flags` plus BELOW_NORMAL when the gate is on (Windows): the priority class is set at creation, so children inherit it."""
    return flags | BELOW_NORMAL if enabled() and os.name == "nt" else flags


# ------------------------------------------------------------------------------------------------------------------- the lock

def _pid_alive(pid):
    if pid <= 0:
        return False
    if os.name == "nt":
        import ctypes
        from ctypes import wintypes
        k = ctypes.WinDLL("kernel32", use_last_error=True)
        k.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        k.OpenProcess.restype = wintypes.HANDLE
        k.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
        k.CloseHandle.argtypes = [wintypes.HANDLE]
        h = k.OpenProcess(0x1000, False, pid)  # PROCESS_QUERY_LIMITED_INFORMATION
        if not h:
            return ctypes.get_last_error() == 5  # access denied: it exists
        try:
            code = wintypes.DWORD()
            return bool(k.GetExitCodeProcess(h, ctypes.byref(code))) and code.value == 259  # STILL_ACTIVE
        finally:
            k.CloseHandle(h)
    try:
        os.kill(pid, 0)
    except ProcessLookupError:
        return False
    except PermissionError:
        return True
    return True


def _stale_secs():
    return _float_env("MCR_PC_STALE_SECS", 600)


def _slot_path(i):
    return lock_dir() / ("pc-game.lock" if i == 0 else f"pc-game-{i}.lock")


def _read(path):
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None


def _holder_live(path):
    """The holder info of a slot file when it is held by a live process with a fresh heartbeat, else None (and the file is stale)."""
    info = _read(path)
    try:
        age = time.time() - path.stat().st_mtime
    except OSError:
        return None
    if info is None:
        return {"pid": 0, "cmd": "(unreadable)", "since": time.time()} if age < 5 else None  # being written right now
    if not _pid_alive(int(info.get("pid", 0))) or age > _stale_secs():
        return None
    return info


class _Guard:
    """A short O_EXCL file around the check-and-take, so two takers never both take over the same stale slot."""

    def __init__(self):
        self.path = lock_dir() / "pc-game.guard"

    def __enter__(self):
        end = time.monotonic() + 15
        while True:
            try:
                os.close(os.open(self.path, os.O_CREAT | os.O_EXCL | os.O_WRONLY))
                return self
            except FileExistsError:
                try:
                    if time.time() - self.path.stat().st_mtime > 30:  # a taker that died inside
                        self.path.unlink()
                        continue
                except OSError:
                    continue
                if time.monotonic() > end:
                    raise TimeoutError("pc-game.guard is stuck")
                time.sleep(0.02)

    def __exit__(self, *exc):
        try:
            self.path.unlink()
        except OSError:
            pass


def _queue_dir():
    return lock_dir() / "pc-game.q"


def _live_tickets():
    out = []
    try:
        names = sorted(os.listdir(_queue_dir()))
    except OSError:
        return out
    for n in names:
        try:
            pid = int(n.split("-")[1].split(".")[0])
        except (IndexError, ValueError):
            continue
        if _pid_alive(pid):
            out.append(n)
        else:
            try:
                (_queue_dir() / n).unlink()
            except OSError:
                pass
    return out


def _is_bench_ticket(name):
    return name.endswith(".bench.q")


def _describe(info):
    since = info.get("since")
    age = f"{time.time() - since:.0f} s" if isinstance(since, (int, float)) else "?"
    return f"{'BENCH ' if info.get('bench') else ''}pid {info.get('pid')} for {age}: {info.get('cmd', '')}"


class _State:
    def __init__(self):
        self.lock = threading.RLock()
        self.count = 0
        self.slot = None  # the slot files (list) this process holds: one, or all of them for a bench (None when it inherits)
        self.stop = threading.Event()


_S = _State()


def _write_slot(p, label, bench):
    try:
        fd = os.open(p, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
    except FileExistsError:
        return False
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        info = {"pid": os.getpid(), "cmd": label, "since": time.time()}
        if bench:
            info["bench"] = True
        json.dump(info, f)
    return True


def _try_take(label, ticket, bench=False):
    """One attempt, under the guard: returns (the taken slot files or None, the holders seen, the queue position).
    A normal session takes one free slot (the highest free one: slot 0 stays for old one-slot code) when its queue position is
    below the free count and no bench is queued ahead of it; a bench takes every slot, at the head of the queue and only when all
    of them are free."""
    holders = []
    free = []
    n = slots()
    for i in range(n):
        p = _slot_path(i)
        if not p.exists():
            free.append(i)
            continue
        info = _holder_live(p)
        if info is None:
            try:
                p.unlink()
                log(f"took over the stale lock {p.name}")
            except OSError:
                pass
            free.append(i)
        else:
            holders.append(info)
    queue = _live_tickets()
    pos = queue.index(ticket) if ticket in queue else 0
    if bench:
        if pos != 0 or len(free) < n:
            return None, holders, pos
        taken = []
        for i in range(n):
            p = _slot_path(i)
            if not _write_slot(p, label, True):
                for t in taken:  # somebody (old code) slipped in: give back and retry
                    try:
                        t.unlink()
                    except OSError:
                        pass
                return None, holders, pos
            taken.append(p)
        return taken, holders, pos
    if any(_is_bench_ticket(q) for q in queue[:pos]):
        return None, holders, pos  # a bench queued ahead blocks the later takers
    free.sort(reverse=True)
    if pos < len(free):
        p = _slot_path(free[pos])
        if _write_slot(p, label, False):
            return [p], holders, pos
    return None, holders, pos


def _inherited():
    """True when a parent script that holds a slot (its pid is in MCR_PC_GAME_HOLDER) started this process."""
    try:
        parent = int(os.environ.get(HOLDER_ENV, "0"))
    except ValueError:
        return False
    if parent <= 0 or parent == os.getpid():
        return False
    for i in range(slots()):
        info = _holder_live(_slot_path(i))
        if info and info.get("pid") == parent:
            return True
    return False


def acquire(label, timeout=None, poll=None, bench=None):
    """Take (or re-enter) the PC game session. Blocks in the queue; False when the gate is off. `bench` (default: MCR_PC_BENCH=1 in
    the environment) makes it an exclusive benchmark session (see the module docstring)."""
    if not enabled():
        return False
    with _S.lock:
        bench = bench_env() if bench is None else bench
        if _S.count > 0:
            _S.count += 1
            return True
        if _inherited():
            if bench:
                log("WARNING: a bench started under a normal session's slot is not exclusive (the parent script holds one slot)")
            _S.count = 1
            _S.slot = None
            return True
        try:
            lock_dir().mkdir(parents=True, exist_ok=True)
            _queue_dir().mkdir(exist_ok=True)
        except OSError as e:
            log(f"WARNING: cannot use {lock_dir()} ({e}); running WITHOUT the one-session gate")
            return False
        timeout = _float_env("MCR_PC_GATE_TIMEOUT", DEFAULT_TIMEOUT) if timeout is None else timeout
        poll = _float_env("MCR_PC_GATE_POLL", 2.0) if poll is None else poll
        ticket = f"{time.time_ns():020d}-{os.getpid()}{'.bench' if bench else ''}.q"
        (_queue_dir() / ticket).write_text(label, encoding="utf-8")
        start = last = time.monotonic()
        waited = False
        try:
            while True:
                with _Guard():
                    slot, holders, pos = _try_take(label, ticket, bench)
                if slot is not None:
                    break
                now = time.monotonic()
                if not waited or now - last >= 60:
                    who = "; ".join(_describe(h) for h in holders) or "(the slot is being released)"
                    log(f"waiting for the PC game slot{' (BENCH: needs ALL the slots)' if bench else ''} (queue position {pos + 1}, "
                        f"held by {who}); new: {label}")
                    waited, last = True, now
                if now - start > timeout:
                    raise TimeoutError(f"pc-gate: no PC game slot after {timeout:.0f} s (held by "
                                       f"{'; '.join(_describe(h) for h in holders)})")
                time.sleep(poll)
        finally:
            try:
                (_queue_dir() / ticket).unlink()
            except OSError:
                pass
        if waited:
            log(f"got the PC game slot after {time.monotonic() - start:.0f} s")
        else:
            log(f"PC game slot taken{' (bench, all slots)' if bench else ''}: {label}")
        _S.count, _S.slot = 1, slot
        os.environ[HOLDER_ENV] = str(os.getpid())
        _S.stop = threading.Event()
        threading.Thread(target=_beat, args=(list(slot), _S.stop), daemon=True).start()
        return True


def _beat(paths, stop):
    while not stop.wait(HEARTBEAT):
        for path in paths:
            try:
                os.utime(path)
            except OSError:
                return


def release():
    with _S.lock:
        if _S.count <= 0:
            return
        _S.count -= 1
        if _S.count:
            return
        slot, _S.slot = _S.slot, None
        _S.stop.set()
        if slot is not None:
            for path in slot:
                info = _read(path)
                if info is None or info.get("pid") == os.getpid():
                    try:
                        path.unlink()
                    except OSError:
                        pass
            if os.environ.get(HOLDER_ENV) == str(os.getpid()):
                del os.environ[HOLDER_ENV]
            log("PC game slot released")


def _release_all():
    with _S.lock:
        _S.count = min(_S.count, 1)
    release()


atexit.register(_release_all)


class session:
    """`with pc_gate.session("label"):` holds the slot for the block (re-entrant)."""

    def __init__(self, label="session", bench=None):
        self.label, self.bench, self.held = label, bench, False

    def __enter__(self):
        self.held = acquire(self.label, bench=self.bench)
        return self

    def __exit__(self, *exc):
        if self.held:
            release()


def label_of(cmd):
    text = cmd if isinstance(cmd, str) else subprocess.list2cmdline([str(c) for c in cmd])
    return f"{os.getpid()}:{text}"[:200]


def watch(proc, held):
    """Release the slot when `proc` has exited (a daemon thread: the script may never wait for it)."""
    if not held:
        return None

    def run():
        try:
            proc.wait()
        except Exception:
            pass
        release()

    t = threading.Thread(target=run, daemon=True)
    t.start()
    return t


def with_holder(env):
    """`env` (default: this process's) with the holder variable, so a child script inherits the session, and the low-power caps (`low_power_env`)."""
    out = low_power_env(env)
    if HOLDER_ENV in os.environ:
        out[HOLDER_ENV] = os.environ[HOLDER_ENV]
    return out


def popen(cmd, **kw):
    """subprocess.Popen under the gate: waits for the slot, below-normal priority, CPU mask, the slot is released when it exits."""
    bench = kw.pop("bench", None)
    if not enabled():
        return subprocess.Popen(cmd, **kw)
    if bench is None and kw.get("env") is not None:
        bench = bench_env(kw["env"]) or None
    held = acquire(label_of(cmd), bench=bench)
    try:
        kw = dict(kw)
        kw["env"] = with_holder(kw.get("env"))
        if os.name == "nt":
            kw["creationflags"] = creation_flags(kw.get("creationflags", 0))
        proc = subprocess.Popen(cmd, **kw)
    except BaseException:
        if held:
            release()
        raise
    register_own(proc.pid)
    apply(proc.pid, name=os.path.basename(str(cmd.split()[0] if isinstance(cmd, str) else cmd[0]).strip('"')))
    proc._pc_watcher = watch(proc, held)
    return proc


def run(cmd, input=None, capture_output=False, timeout=None, check=False, **kw):
    """subprocess.run under the gate (the slot is held until the process ended). `bench=True`: an exclusive benchmark session."""
    if capture_output:
        kw["stdout"] = kw["stderr"] = subprocess.PIPE
    with popen(cmd, **kw) as p:
        try:
            out, err = p.communicate(input, timeout=timeout)
        except subprocess.TimeoutExpired as e:
            p.kill()
            p.communicate()
            raise subprocess.TimeoutExpired(cmd, timeout, output=e.output, stderr=e.stderr)
        except BaseException:
            p.kill()
            raise
        r = subprocess.CompletedProcess(cmd, p.poll(), out, err)
    t = getattr(p, "_pc_watcher", None)
    if t is not None:
        t.join(10)  # the slot is free when run() returns
    if check:
        r.check_returncode()
    return r


def status():
    d = lock_dir()
    lines = []
    for i in range(slots()):
        p = _slot_path(i)
        info = _holder_live(p) if p.exists() else None
        lines.append(f"slot {i}: " + (_describe(info) if info else "free"))
    q = _live_tickets()
    lines.append(f"slots in use: {sum(1 for l in lines if not l.endswith('free'))} of {slots()}")
    lines.append(f"queue: {len(q)} waiting")
    for n in q:
        try:
            label = (_queue_dir() / n).read_text(encoding="utf-8")
        except OSError:
            label = ""
        lines.append(f"  {'BENCH ' if _is_bench_ticket(n) else ''}{n}: {label}")
    return f"lock dir {d}\n" + "\n".join(lines)


def main(argv):
    if argv and argv[0] == "status":
        print(status())
        return 0
    if argv and argv[0] == "run":
        rest = argv[1:]
        bench = False
        while rest and rest[0] in ("--bench", "--full-power"):
            if rest[0] == "--bench":
                bench = True
            else:
                os.environ["MCR_PC_FULL_POWER"] = "1"
            rest = rest[1:]
        cmd = rest[1:] if rest and rest[0] == "--" else rest
        if not cmd:
            print("usage: pc_gate.py run [--bench] [--full-power] -- <command> | status", file=sys.stderr)
            return 2
        return run(cmd, bench=True if bench else None).returncode
    print("usage: pc_gate.py status | run [--bench] [--full-power] -- <command>", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
