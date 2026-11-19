"""The smoke test of package_personal.py: the exact exes that go into the zip (the dist build cross-compiled for Windows) are started once
before they are packed, because no gate ever runs that build.

    smoke(client_exe, server_exe, jar, work) -> list of problems (empty: OK)

  1. mc-client.exe on a small new world (`--open new:3:creative`, the integrated server) with the scripted steps of `WORLD_STEPS`:
     ~120 frames on Vulkan, the inventory opens and closes, quit (the integrated server saves the world on the way out);
  2. mc_serve.exe on 127.0.0.1 (a free port), mc-client.exe `--connect`s, stands in its world, quits; "stop" on the server's console.

A failure is a crash / panic in a log, a crash report, a non-zero exit, a client that never printed the quit step or the Vulkan line, a
world without level.dat, a validation error count above 0 (only when the layer is switched on: `validation=True`, the user's PC has none),
or the time budget (`BUDGET` seconds of running time for everything; the time spent waiting for the PC game slot (pc_gate: popen blocks
until a slot is free, e.g. behind an exclusive benchmark) is not part of it, but one wait is capped by `GATE_WAIT_CAP`). Only the processes started here are killed (their pids), never by name.
The window never takes focus (bgproc: MC_NO_FOCUS=1, SW_SHOWNOACTIVATE). Nothing here runs in land / preland.
"""
import os
import re
import shutil
import socket
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bgproc  # noqa: E402

BUDGET = 120.0
GATE_WAIT_CAP = 1800.0  # one wait for a PC game slot (30 min); longer is a problem, not a smoke timeout
SEED = 3
# ~120 frames, the inventory (survival / creative screen) opens and closes, then the client quits (and saves)
WORLD_STEPS = "wait:120|inv|untilscreen|wait:20|esc|wait:20|quit"
CONNECT_STEPS = "wait:20|quit"
# pauseOnLostFocus: an unfocused window must not pause the game; renderDistance 3 = tiny
OPTIONS = "pauseOnLostFocus:false\ndifficulty:0\nrenderDistance:3\n"
BAD_MARKERS = ("panicked at", "Game crashed!", "[client] DEAD", "Unexpected error in the client")


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


def log_problems(name, text, validation=False):
    """What a process's log says went wrong (panic, crash report text, validation errors)."""
    out = [f"{name}: the log has '{m}'" for m in BAD_MARKERS if m in text]
    if validation:
        for m in re.finditer(r"\[render-vk\] validation: (\d+) errors", text):
            if int(m.group(1)) > 0:
                out.append(f"{name}: {m.group(1)} Vulkan validation errors")
    return out


def client_problems(name, code, timed_out, text, game, steps_done, world=None, validation=False):
    """Judges one client run: exit code, the log, crash reports, the markers of a complete run, the saved world."""
    if timed_out:
        return [f"{name}: timed out (the budget ran out)"]
    out = log_problems(name, text, validation)
    if code != 0:
        out.append(f"{name}: exit code {code}")
    crashes = list((game / "crash-reports").glob("*")) if (game / "crash-reports").is_dir() else []
    if crashes:
        out.append(f"{name}: crash report {crashes[0]}")
    if "[client] Vulkan renderer:" not in text:
        out.append(f"{name}: the Vulkan renderer did not start (see the log)")
    if f"[client] step: {steps_done}" not in text:
        out.append(f"{name}: the scripted run never reached '{steps_done}'")
    if world is not None and not (world / "level.dat").is_file():
        out.append(f"{name}: no level.dat in {world} (the world was not saved)")
    return out


def _wait(proc, deadline):
    """Waits for `proc` until the shared deadline: True when it ended."""
    try:
        proc.wait(timeout=max(deadline - time.monotonic(), 0.1))
        return True
    except subprocess.TimeoutExpired:
        return False


def _kill(proc):
    """Kills only this process (its pid) and what it started."""
    if proc is not None and proc.poll() is None:
        if os.name == "nt" and isinstance(proc, subprocess.Popen):  # (the tests' fakes have made-up pids)
            subprocess.run(["taskkill", "/T", "/F", "/PID", str(proc.pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        proc.kill()
        try:
            proc.wait(timeout=10)
        except subprocess.TimeoutExpired:
            pass


def _read(path):
    return Path(path).read_text(encoding="utf-8", errors="replace") if Path(path).is_file() else ""


def _client(popen, exe, jar, game, log, args, validation):
    game.mkdir(parents=True, exist_ok=True)
    (game / "options.txt").write_text(OPTIONS)
    env = dict(os.environ, MC_NO_FOCUS="1", MC_BG_FPS="60")
    if validation:
        env["MC_VK_VALIDATION"] = "1"
    cmd = [str(exe), "--jar", str(jar), "--gameDir", str(game), "--username", "Smoke", "--no-tips", "--width", "854", "--height", "480", *args]
    with open(log, "w", encoding="utf-8") as f:
        return popen(cmd, cwd=str(game), env=env, stdout=f, stderr=subprocess.STDOUT)


class _Clock:
    """The shared deadline; the time `popen` spends waiting for a PC gate slot pushes it back (the budget counts running time only)."""

    def __init__(self, budget, cap):
        self.deadline = time.monotonic() + budget
        self.cap = cap
        self.too_long = None

    def gated(self, popen):
        def start(*a, **kw):
            t0 = time.monotonic()
            proc = popen(*a, **kw)
            waited = time.monotonic() - t0
            if waited > self.cap and self.too_long is None:
                self.too_long = waited
            self.deadline += waited
            return proc
        return start


def smoke(client, server, jar, work, validation=False, budget=BUDGET, popen=bgproc.popen_background, free_port=free_port, gate_cap=GATE_WAIT_CAP):
    """Runs both smoke steps; returns the list of problems. `popen` starts a process (tests pass a fake)."""
    work = Path(work)
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    for f in (client, server, jar):
        if not Path(f).is_file():
            return [f"smoke: missing {f}"]
    clock = _Clock(budget, gate_cap)
    popen = clock.gated(popen)
    started = []
    problems = []
    try:
        # 1. a new world on the integrated server
        game = work / "game-sp"
        p = _client(popen, client, jar, game, work / "client-sp.log", ["--open", f"new:{SEED}:creative", "--do", WORLD_STEPS], validation)
        started.append(p)
        if clock.too_long:
            return [f"smoke: waited {clock.too_long:.0f} s for a PC game slot (cap {gate_cap:.0f} s)"]
        ended = _wait(p, clock.deadline)
        if not ended:
            _kill(p)
        problems += client_problems("client (new world)", p.returncode, not ended, _read(work / "client-sp.log"), game, "quit",
                                    world=game / "saves" / f"Preview {SEED}", validation=validation)
        if problems:
            return problems
        # 2. mc_serve on loopback and a client that joins it
        port = free_port()
        sdir = work / "server"
        (sdir / "world").mkdir(parents=True)
        slog = work / "server.log"
        with open(slog, "w", encoding="utf-8") as f:
            srv = popen([str(server), "--host", "127.0.0.1", "--port", str(port), "--world", str(sdir / "world"), "--files", str(sdir),
                         "--jar", str(jar), "--seed", str(SEED), "--view", "4"],
                        cwd=str(sdir), stdin=subprocess.PIPE, stdout=f, stderr=subprocess.STDOUT, text=True)
        started.append(srv)
        if clock.too_long:
            return [f"smoke: waited {clock.too_long:.0f} s for a PC game slot (cap {gate_cap:.0f} s)"]
        while "Listening on" not in _read(slog):
            if srv.poll() is not None or time.monotonic() > clock.deadline:
                return [f"mc_serve: did not start listening ({'exited ' + str(srv.returncode) if srv.poll() is not None else 'timed out'})"] + log_problems("mc_serve", _read(slog))
            time.sleep(0.2)
        game = work / "game-mp"
        c = _client(popen, client, jar, game, work / "client-mp.log", ["--connect", f"127.0.0.1:{port}", "--do", CONNECT_STEPS], validation)
        started.append(c)
        if clock.too_long:
            return [f"smoke: waited {clock.too_long:.0f} s for a PC game slot (cap {gate_cap:.0f} s)"]
        ended = _wait(c, clock.deadline)
        if not ended:
            _kill(c)
        problems += client_problems("client (join)", c.returncode, not ended, _read(work / "client-mp.log"), game, "quit", validation=validation)
        # (the console's "stop": the server saves and exits)
        try:
            srv.stdin.write("stop\n")
            srv.stdin.flush()
        except OSError:
            pass
        if not _wait(srv, clock.deadline):
            problems.append("mc_serve: did not stop on 'stop'")
            _kill(srv)
        elif srv.returncode != 0:
            problems.append(f"mc_serve: exit code {srv.returncode}")
        stext = _read(slog)
        problems += log_problems("mc_serve", stext)
        if "Smoke [" not in stext or "logged in" not in stext:
            problems.append("mc_serve: the client never logged in (see server.log)")
        return problems
    finally:
        for p in started:
            _kill(p)
