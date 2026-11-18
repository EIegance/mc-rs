"""The PC game gate (user 2026-11-17: several agents ran 3+ mc-client.exe and local mc_serve.exe servers at once and the PC overheated).

Every game process an agent script starts on the user's PC (client windows, local servers, bots, benches) goes through `bgproc`
(`popen_background`, `run_background`, `call_background`, `popen_game`, `run_game`, `call_game`), which uses this module:

  1. ONE agent game session at a time, machine-wide. The holder is a lock file `U:/mcwt/locks/pc-game.lock` ({pid, cmd, since}); the
     others wait in a FIFO queue (`pc-game.q/`) and log who holds it. A lock whose pid is dead (or whose heartbeat is older than
     MCR_PC_STALE_SECS, default 600) is taken over. A session is the script process: the lock is held while any game process the
     script started is alive (refcounted, re-entrant: a client plus its server, `-j 4` scene runs and child scripts inherit it through
     MCR_PC_GAME_HOLDER). MCR_PC_GAME_SLOTS (default 1) raises the number of simultaneous sessions; MCR_PC_GATE_TIMEOUT (default
     14400 s) ends the wait with a TimeoutError.
  2. BELOW_NORMAL priority class for the game process (children inherit it: a client's local server too).
  3. CPU cap: an affinity mask of MCR_PC_CPU_FRACTION (default 0.5) of the allowed logical cores (the HIGHEST ones: core 0 keeps taking
     the OS interrupts and the user's own work). MCR_PC_FULL_CPU=1 opts out of the mask (priority and the lock stay). A benchmark that
     measures CPU must run its A and B arms with the SAME setting (the line logged at each launch shows it).
  4. Only the processes this module launched are ever touched (`apply` refuses any other pid): the launcher, the user's own game and
     their installed build's mc_serve are never affected.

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
        return max(1, int(os.environ.get("MCR_PC_GAME_SLOTS", "1")))
    except ValueError:
        return 1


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


class Policy:
    def __init__(self, on, mask, ncpu, allowed):
        self.on, self.mask, self.ncpu, self.allowed = on, mask, ncpu, allowed

    def describe(self):
        if not self.on:
            return "gate off"
        cap = f"affinity 0x{self.mask:X} ({bin(self.mask).count('1')} of {self.ncpu} cpus, fraction {cpu_fraction():g})" if self.mask \
            else ("all cpus (MCR_PC_FULL_CPU=1)" if full_cpu() else f"all {self.ncpu} cpus")
        return f"priority below-normal, {cap}"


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
    mask = None if full_cpu() else cpu_mask(allowed, cpu_fraction())
    return Policy(True, mask, ncpu, allowed)


def _win_apply(pid, priority, mask):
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
    finally:
        k.CloseHandle(h)


def _set_priority_and_affinity(pid, priority, mask):
    """The one place that changes a process (patched by the tests). Off Windows: nice only."""
    if os.name == "nt":
        _win_apply(pid, priority, mask)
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


def _describe(info):
    since = info.get("since")
    age = f"{time.time() - since:.0f} s" if isinstance(since, (int, float)) else "?"
    return f"pid {info.get('pid')} for {age}: {info.get('cmd', '')}"


class _State:
    def __init__(self):
        self.lock = threading.RLock()
        self.count = 0
        self.slot = None  # the slot file this process holds (None when it inherits the session)
        self.stop = threading.Event()


_S = _State()


def _try_take(label, ticket):
    """One attempt, under the guard: returns the taken slot path, or None with a dict of the holders seen."""
    holders = []
    free = []
    for i in range(slots()):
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
    if pos < len(free):
        i = free[pos]
        p = _slot_path(i)
        try:
            fd = os.open(p, os.O_CREAT | os.O_EXCL | os.O_WRONLY)
        except FileExistsError:
            return None, holders, pos
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            json.dump({"pid": os.getpid(), "cmd": label, "since": time.time()}, f)
        return p, holders, pos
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


def acquire(label, timeout=None, poll=None):
    """Take (or re-enter) the PC game session. Blocks in the queue; False when the gate is off."""
    if not enabled():
        return False
    with _S.lock:
        if _S.count > 0:
            _S.count += 1
            return True
        if _inherited():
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
        ticket = f"{time.time_ns():020d}-{os.getpid()}.q"
        (_queue_dir() / ticket).write_text(label, encoding="utf-8")
        start = last = time.monotonic()
        waited = False
        try:
            while True:
                with _Guard():
                    slot, holders, pos = _try_take(label, ticket)
                if slot is not None:
                    break
                now = time.monotonic()
                if not waited or now - last >= 60:
                    who = "; ".join(_describe(h) for h in holders) or "(the slot is being released)"
                    log(f"waiting for the PC game slot (queue position {pos + 1}, held by {who}); new: {label}")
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
            log(f"PC game slot taken: {label}")
        _S.count, _S.slot = 1, slot
        os.environ[HOLDER_ENV] = str(os.getpid())
        _S.stop = threading.Event()
        threading.Thread(target=_beat, args=(slot, _S.stop), daemon=True).start()
        return True


def _beat(path, stop):
    while not stop.wait(HEARTBEAT):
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
            info = _read(slot)
            if info is None or info.get("pid") == os.getpid():
                try:
                    slot.unlink()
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

    def __init__(self, label="session"):
        self.label, self.held = label, False

    def __enter__(self):
        self.held = acquire(self.label)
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
    """`env` (default: this process's) with the holder variable, so a child script inherits the session."""
    out = dict(os.environ if env is None else env)
    if HOLDER_ENV in os.environ:
        out[HOLDER_ENV] = os.environ[HOLDER_ENV]
    return out


def popen(cmd, **kw):
    """subprocess.Popen under the gate: waits for the slot, below-normal priority, CPU mask, the slot is released when it exits."""
    if not enabled():
        return subprocess.Popen(cmd, **kw)
    held = acquire(label_of(cmd))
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
    """subprocess.run under the gate (the slot is held until the process ended)."""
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
    lines.append(f"queue: {len(q)} waiting" + "".join(f"\n  {n}" for n in q))
    return f"lock dir {d}\n" + "\n".join(lines)


def main(argv):
    if argv and argv[0] == "status":
        print(status())
        return 0
    if argv and argv[0] == "run":
        cmd = argv[2:] if len(argv) > 1 and argv[1] == "--" else argv[1:]
        if not cmd:
            print("usage: pc_gate.py run -- <command> | status", file=sys.stderr)
            return 2
        return run(cmd).returncode
    print("usage: pc_gate.py status | run -- <command>", file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
