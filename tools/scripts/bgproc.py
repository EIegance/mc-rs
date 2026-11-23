"""Start a game window (the Rust client or the original Java client) in the background (D216).

User rule (2026-10-21): a test window NEVER takes the keyboard, the mouse or the window focus of the user's PC. Every script that
starts a client window goes through this module, never through bare `subprocess.Popen` / `subprocess.run`:

    import bgproc
    proc = bgproc.popen_background(cmd, cwd=game, env=env, stdout=lf, stderr=subprocess.STDOUT)
    r = bgproc.run_background(cmd, cwd=game, timeout=600, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)

What it does (Windows):
  * The Rust client (`mc-client`) is a background test window by itself unless it gets `--user` (it opens with `with_active(false)`
    and never grabs, warps or hides the cursor); here it is started with STARTUPINFO SW_SHOWNOACTIVATE and MC_NO_FOCUS=1 as well.
  * The original client (a `java` process): LWJGL calls SetForegroundWindow / SetFocus itself after it creates its window, so no show
    command helps (measured 2026-10-21: SW_SHOWNOACTIVATE still took the focus; SW_SHOWMINNOACTIVE did not, but a minimised window
    renders black). A window on a desktop other than the input desktop can never have the focus, so a `java` process is created on a
    hidden desktop of its own ("mcbg", CreateProcessW with lpDesktop; Python's subprocess cannot set that). Its OpenGL context works
    there (the screenshots are identical); nothing is shown and no input reaches it. `BGPROC_DESKTOP=0` turns that off.
  * `popen_background` on that path returns a `DesktopProcess` (pid, poll, wait, kill, terminate, returncode); stdout / stderr may be a
    file object, DEVNULL or (run_background only) PIPE; there is no stdin pipe.

  * The PC thermal gate (pc_gate.py, 2026-11-17): every game process started here (client, local server, bot, bench) waits for one of
    the machine-wide "PC game session" slots (MCR_PC_GAME_SLOTS, default 3), runs at BELOW_NORMAL priority with an affinity mask of half
    the cores, the same cores for every session (MCR_PC_CPU_FRACTION, MCR_PC_FULL_CPU=1 opts out; MCR_PC_GATE=0 turns it off). A game
    or server that is not a window (a dedicated server, a bot, a bench probe) uses `popen_game` / `run_game` / `call_game`: the same
    gate, no focus handling. A BENCHMARK (fps / GPU ms / CPU ms numbers) is exclusive: call `bgproc.mark_bench()` at the top of the
    script (or pass `bench=True` to one launch, or set MCR_PC_BENCH=1); it then waits for every other session to end and holds all slots.

`foreground_window()` / `cursor_pos()` are for the checks: the handle of the window that has the focus now, the mouse position.
"""
import os
import subprocess
import sys
import threading
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import pc_gate  # noqa: E402

SW_SHOWNOACTIVATE = 4
SW_SHOWMINNOACTIVE = 7
SHOW = SW_SHOWNOACTIVATE  # the show command of the Rust client's STARTUPINFO

DESKTOP_NAME = "mcbg"
_DESKTOP = None


def no_activate(show=None):
    """A STARTUPINFO that shows the new process's first window without activating it (None off Windows)."""
    if os.name != "nt":
        return None
    si = subprocess.STARTUPINFO()
    si.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    si.wShowWindow = SHOW if show is None else show
    return si


def background_env(env=None):
    """`env` (default: this process's environment) plus MC_NO_FOCUS=1 unless it is already set."""
    out = dict(os.environ if env is None else env)
    out.setdefault("MC_NO_FOCUS", "1")
    return out


def _is_java(cmd):
    first = cmd.split()[0] if isinstance(cmd, str) else str(cmd[0])
    return os.path.basename(first.strip('"')).lower().startswith("java")


def _use_desktop(cmd):
    return os.name == "nt" and os.environ.get("BGPROC_DESKTOP", "1") != "0" and _is_java(cmd)


def _win():
    import ctypes
    from ctypes import wintypes
    k = ctypes.WinDLL("kernel32", use_last_error=True)
    u = ctypes.WinDLL("user32", use_last_error=True)

    class STARTUPINFOW(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("lpReserved", wintypes.LPWSTR), ("lpDesktop", wintypes.LPWSTR), ("lpTitle", wintypes.LPWSTR),
                    ("dwX", wintypes.DWORD), ("dwY", wintypes.DWORD), ("dwXSize", wintypes.DWORD), ("dwYSize", wintypes.DWORD),
                    ("dwXCountChars", wintypes.DWORD), ("dwYCountChars", wintypes.DWORD), ("dwFillAttribute", wintypes.DWORD),
                    ("dwFlags", wintypes.DWORD), ("wShowWindow", wintypes.WORD), ("cbReserved2", wintypes.WORD),
                    ("lpReserved2", ctypes.c_void_p), ("hStdInput", wintypes.HANDLE), ("hStdOutput", wintypes.HANDLE),
                    ("hStdError", wintypes.HANDLE)]

    class PROCESS_INFORMATION(ctypes.Structure):
        _fields_ = [("hProcess", wintypes.HANDLE), ("hThread", wintypes.HANDLE), ("dwProcessId", wintypes.DWORD),
                    ("dwThreadId", wintypes.DWORD)]

    k.CreateProcessW.argtypes = [wintypes.LPCWSTR, wintypes.LPWSTR, ctypes.c_void_p, ctypes.c_void_p, wintypes.BOOL, wintypes.DWORD,
                                 ctypes.c_void_p, wintypes.LPCWSTR, ctypes.POINTER(STARTUPINFOW), ctypes.POINTER(PROCESS_INFORMATION)]
    k.CreateProcessW.restype = wintypes.BOOL
    k.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    k.WaitForSingleObject.restype = wintypes.DWORD
    k.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
    k.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
    k.CloseHandle.argtypes = [wintypes.HANDLE]
    k.GetStdHandle.argtypes = [wintypes.DWORD]
    k.GetStdHandle.restype = wintypes.HANDLE
    u.CreateDesktopW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR, ctypes.c_void_p, wintypes.DWORD, wintypes.DWORD, ctypes.c_void_p]
    u.CreateDesktopW.restype = wintypes.HANDLE
    return ctypes, wintypes, k, u, STARTUPINFOW, PROCESS_INFORMATION


def _desktop():
    global _DESKTOP
    if _DESKTOP is None:
        ctypes, _, _, u, _, _ = _win()
        h = u.CreateDesktopW(DESKTOP_NAME, None, None, 0, 0x10000000, None)  # GENERIC_ALL; a desktop of that name that exists is opened
        if not h:
            raise OSError(f"bgproc: CreateDesktop failed ({ctypes.get_last_error()})")
        _DESKTOP = h
    return _DESKTOP


class DesktopProcess:
    """The little part of subprocess.Popen the scripts use (pid, poll, wait, kill, terminate, returncode) for a process created on the
    hidden desktop. stdout / stderr: None (inherit), a file object or DEVNULL; no pipes."""

    def __init__(self, cmd, cwd=None, env=None, stdin=None, stdout=None, stderr=None, policy=None):
        import msvcrt
        ctypes, wintypes, k, _, SI, PI = _win()
        self._k, self._ctypes, self._wintypes = k, ctypes, wintypes
        self.args = cmd
        self.returncode = None
        self._opened = []
        self._flock = threading.Lock()
        invalid = ctypes.c_void_p(-1).value

        def std(which, std_id):
            if which is None or which == subprocess.STDOUT:
                h = k.GetStdHandle(std_id)
                return None if h in (None, 0, invalid) else h
            if which == subprocess.DEVNULL:
                which = open(os.devnull, "r+b")
                self._opened.append(which)
            if which == subprocess.PIPE:
                raise NotImplementedError("bgproc: a pipe to a window process is not supported; pass a file")
            if hasattr(which, "flush"):
                which.flush()
            return msvcrt.get_osfhandle(which.fileno())

        h_in, h_out = std(stdin, -10 & 0xFFFFFFFF), std(stdout, -11 & 0xFFFFFFFF)
        h_err = h_out if stderr == subprocess.STDOUT else std(stderr, -12 & 0xFFFFFFFF)
        for h in (h_in, h_out, h_err):
            if h:
                try:
                    os.set_handle_inheritable(h, True)
                except OSError:
                    pass
        si = SI()
        si.cb = ctypes.sizeof(SI)
        si.lpDesktop = "WinSta0\\" + DESKTOP_NAME
        si.dwFlags = 0x100  # STARTF_USESTDHANDLES
        si.hStdInput, si.hStdOutput, si.hStdError = h_in, h_out, h_err
        _desktop()
        block = None
        if env is not None:
            text = "".join(f"{name}={value}\0" for name, value in sorted(env.items(), key=lambda kv: kv[0].upper())) + "\0"
            block = ctypes.create_unicode_buffer(text, len(text))
        line = cmd if isinstance(cmd, str) else subprocess.list2cmdline([str(c) for c in cmd])
        pi = PI()
        gated = policy is not None and policy.on
        # CREATE_UNICODE_ENVIRONMENT; a gated process starts suspended + below-normal so its limits are set before it runs
        flags = 0x400 | (0x4 | pc_gate.BELOW_NORMAL if gated else 0)
        k.ResumeThread.argtypes = [wintypes.HANDLE]
        ok = k.CreateProcessW(None, ctypes.create_unicode_buffer(line), None, None, True, flags,
                              block, str(cwd) if cwd else None, ctypes.byref(si), ctypes.byref(pi))
        if not ok:
            raise ctypes.WinError(ctypes.get_last_error())
        self._h = pi.hProcess
        self.pid = pi.dwProcessId
        if gated:
            pc_gate.register_own(self.pid)
            pc_gate.apply(self.pid, policy, name=os.path.basename(line.split()[0].strip('"')))
            k.ResumeThread(pi.hThread)
        k.CloseHandle(pi.hThread)

    def poll(self):
        if self.returncode is None and self._k.WaitForSingleObject(self._h, 0) == 0:
            self._finish()
        return self.returncode

    def _finish(self):
        with self._flock:  # (the gate's watcher thread and the script may both wait)
            if self.returncode is not None:
                return
            code = self._wintypes.DWORD()
            self._k.GetExitCodeProcess(self._h, self._ctypes.byref(code))
            self.returncode = code.value
            self._k.CloseHandle(self._h)
            for f in self._opened:
                f.close()

    def wait(self, timeout=None):
        if self.returncode is None:
            r = self._k.WaitForSingleObject(self._h, 0xFFFFFFFF if timeout is None else int(timeout * 1000))
            if r == 0x102:  # WAIT_TIMEOUT
                raise subprocess.TimeoutExpired(self.args, timeout)
            self._finish()
        return self.returncode

    def kill(self):
        if self.returncode is None:
            self._k.TerminateProcess(self._h, 1)

    terminate = kill

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.kill()
        self.wait()


def _run_on_desktop(cmd, timeout=None, check=False, capture_output=False, text=None, universal_newlines=None, encoding=None, errors=None,
                    stdout=None, stderr=None, **kw):
    import tempfile
    want_text = bool(text or universal_newlines or encoding or errors)
    tmp = None
    if capture_output or stdout == subprocess.PIPE:
        tmp = tempfile.TemporaryFile()
        stdout = tmp
        if capture_output or stderr == subprocess.PIPE:
            stderr = subprocess.STDOUT  # (stderr is merged into stdout on this path)
    p = DesktopProcess(cmd, stdout=stdout, stderr=stderr, policy=pc_gate.policy(), **kw)
    try:
        p.wait(timeout)
    except subprocess.TimeoutExpired:
        p.kill()
        p.wait()
        raise
    out = None
    if tmp is not None:
        tmp.seek(0)
        out = tmp.read()
        tmp.close()
        if want_text:
            out = out.decode(encoding or "utf-8", errors or "strict").replace("\r\n", "\n")
    r = subprocess.CompletedProcess(cmd, p.returncode, out, None)
    if check:
        r.check_returncode()
    return r


def mark_bench(full_power=False):
    """Mark this script (and the child scripts it starts) as a benchmark: its game sessions are EXCLUSIVE (pc_gate: it waits until no
    other session runs and holds every slot, so no screenshot run disturbs its numbers). Call it once, at the start of the script.
    `full_power=True` (a bench that measures frame time: pass it from the script's `--full-power` flag) also turns the gate's LOW POWER mode off
    (EcoQoS, 4 cores, thread and frame caps; pc_gate item 5); the mode each launch ran in is in the `[pc-gate]` line and MCR_PC_POWER."""
    os.environ["MCR_PC_BENCH"] = "1"
    if full_power:
        os.environ["MCR_PC_FULL_POWER"] = "1"


def _kw(kw):
    kw = dict(kw)
    kw["env"] = background_env(kw.get("env"))
    if kw.get("startupinfo") is None:
        kw["startupinfo"] = no_activate()
    if kw["startupinfo"] is None:
        del kw["startupinfo"]  # off Windows the argument does not exist
    return kw


def _desktop_popen(cmd, kw):
    bench = kw.get("bench")
    kw = {k: v for k, v in kw.items() if k not in ("text", "errors", "encoding", "universal_newlines", "startupinfo", "bench")}
    held = pc_gate.acquire(pc_gate.label_of(cmd), bench=bench)
    try:
        proc = DesktopProcess(cmd, policy=pc_gate.policy(), **{**kw, "env": pc_gate.with_holder(background_env(kw.get("env")))})
    except BaseException:
        if held:
            pc_gate.release()
        raise
    pc_gate.watch(proc, held)
    return proc


def popen_background(cmd, **kw):
    """subprocess.Popen for a game window: no activation, MC_NO_FOCUS=1; a `java` process runs on the hidden desktop (Windows).
    Gated (pc_gate): one PC game session at a time, below-normal priority, half the cores."""
    if _use_desktop(cmd):
        return _desktop_popen(cmd, kw)
    return pc_gate.popen(cmd, **_kw(kw))


def run_background(cmd, **kw):
    """subprocess.run for a game window (see popen_background; the slot is held until the process ended)."""
    if _use_desktop(cmd):
        bench = kw.get("bench")
        kw = {k: v for k, v in kw.items() if k not in ("startupinfo", "bench")}
        held = pc_gate.acquire(pc_gate.label_of(cmd), bench=bench)
        try:
            return _run_on_desktop(cmd, **{**kw, "env": pc_gate.with_holder(background_env(kw.get("env")))})
        finally:
            if held:
                pc_gate.release()
    return pc_gate.run(cmd, **_kw(kw))


def call_background(cmd, **kw):
    """subprocess.call for a game window (see popen_background)."""
    if _use_desktop(cmd):
        return popen_background(cmd, **kw).wait()
    return pc_gate.run(cmd, **_kw(kw)).returncode


def popen_game(cmd, **kw):
    """subprocess.Popen for a game process that is no window (local mc_serve, mc_bot, a bench probe): the same gate (one PC game
    session at a time, below-normal priority, half the cores) and nothing else. Never start these with a bare subprocess call."""
    return pc_gate.popen(cmd, **kw)


def run_game(cmd, **kw):
    """subprocess.run for a game process that is no window (see popen_game)."""
    return pc_gate.run(cmd, **kw)


def call_game(cmd, **kw):
    """subprocess.call for a game process that is no window (see popen_game)."""
    return pc_gate.run(cmd, **kw).returncode


def foreground_window():
    """The handle of the window that has the focus now (0 off Windows)."""
    if os.name != "nt":
        return 0
    import ctypes
    return int(ctypes.windll.user32.GetForegroundWindow() or 0)


def cursor_pos():
    """The mouse position (x, y) on screen, or None off Windows."""
    if os.name != "nt":
        return None
    import ctypes
    from ctypes import wintypes
    pt = wintypes.POINT()
    ctypes.windll.user32.GetCursorPos(ctypes.byref(pt))
    return (pt.x, pt.y)
