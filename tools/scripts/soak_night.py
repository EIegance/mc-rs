#!/usr/bin/env python3
"""SOAK-NIGHT: one command for an overnight soak of the final build, in three lanes with a verdict each (docs/SOAK_SERVE.md, section "Overnight soak").

    python -I tools/scripts/soak_night.py run [--hours 14] [--bin-dir DIR] [--vm auto] [--lanes pc,vm,agent] [--smoke [--smoke-minutes 4]] [--out DIR]
    python -I tools/scripts/soak_night.py plan [--hours 14]          # the schedule, nothing started
    python -I tools/scripts/soak_night.py summarize --out DIR        # SUMMARY.md again from the raw results (a lane that was run by hand)

Lanes (they run side by side; the PC lane never starts cargo, the VM lane builds on a VM):
  pc     up to 3 game sessions at once (bgproc / pc_gate: background windows, below normal priority, the same half of the cores; a job per slot, in turn):
         lod-fly-32 / lod-fly-16  `MC_BENCH_SPEC` flights (bench.rs) over NEW land with the distant terrain on (render distance 32 / 16): holes, VRAM / RSS growth,
                                  hitches, `[lod-*]` errors, the LOD disk cache against its budget
         sp-defaults / sp-heavy   single player through the integrated server, scripted player + console + LAN bots (soak_integrated.py's script) with the
                                  registry defaults / with the heavy extensions (distant terrain, render distance 16) on
         village                  a village (/locate): villagers, guards, bandit villages, ragdolls, weather, day / night cycles, summoned mobs
         dims                     the creative portal save of P7-1: overworld <-> Nether hops (walk in, die in the Nether, respawn), controller on the phase log
         deep                     a tall world: `tp` between the surface and the Deep (y -100 .. 100) while the script plays
         mp-defaults              mc_serve on 127.0.0.1 + the client as a plain multiplayer client + bots
         hdr                      sp-heavy with `MC_OPT_HDR=on` (the HDR swap chain; a display without HDR falls back, the job still checks the crash / leak side)
         Tracked per job every `--sample` s: RSS, VRAM (Windows GPU Process Memory counter), frame time p50 / p99 and hitches (> 100 ms, > 250 ms, > 1 s) from
         `MC_PHASE_LOG`, the log's problem lines (panic, crash, not ported, `[lod-*]` errors, Vulkan errors), exit codes, the LOD cache size. Per hour in the table.
  vm     on a VM (built there): `longhaul` mc_serve + 12..24 churning bots in cycles of `--cycle-min` with a restart each cycle (every 4th a kill -9), the world
         integrity checked after each stop (level.dat, region headers + sampled chunks, player files), TPS / memory per hour; `presets` every world-gen preset for a few
         minutes with bots.
  agent  on the same VM: a real `mc-agent` (user mode; `--agent-systemd` for a dedicated VM: real systemd unit) driven by `agent_soak` (crates/mc-agent/src/bin):
         file ops, uploads / downloads with sha256, uploads with the connection cut and resumed, backups, restarts, reconnects; agent RSS / fds / threads, disk, log size.

Output (default U:/mcwt/reports/soak-night-<date>/): SUMMARY.md (per job PASS / WARN / FAIL, the first error lines, the memory slope per hour, screenshots), `pc/<job>/`
(client logs, series.jsonl, phase logs, shots), `vm/` (what the VM job fetched back). Every process started here is killed in `finally`, by pid only.
Needs for the PC lane: <bin-dir>/mc-client.exe, mc_serve.exe (+ mc_bot.exe for the bots; `cross_build.py --extra-exe mc_bot.exe`), vendor-private/1.6.4/client.jar.
"""
import argparse
import datetime
import gzip
import json
import os
import random
import re
import shutil
import statistics
import struct
import subprocess
import sys
import threading
import time
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(HERE))
EXE = ".exe" if os.name == "nt" else ""
NAME = "Soak"

PROBLEM = re.compile(r"panicked at|Encountered an unexpected exception|Game crashed|not ported|Failed to handle packet|Internal server error|"
                     r"integrated server ended with an error|DEVICE_LOST|VK_ERROR|validation error|out of memory|stack overflow|fatal runtime error", re.I)
LOD_ERR = re.compile(r"^\[lod[a-z-]*\].*(\berror\b|errors: [1-9]|failed(?!: 0)|could not|panicked)", re.I)
BOT_BAD = re.compile(r"panicked|Failed to handle packet|not ported|stack overflow|Internal server error", re.I)
HITCHES = (100, 250, 1000)


# ------------------------------------------------------------------ numbers
def slope_per_hour(pts):
    """Least squares slope of [(seconds, value)] in value / hour; None when there are fewer than 4 points or less than 5 minutes of them."""
    pts = [(t, v) for t, v in pts if v is not None]
    if len(pts) < 4 or pts[-1][0] - pts[0][0] < 300:
        return None
    mt = statistics.fmean(t for t, _ in pts)
    mv = statistics.fmean(v for _, v in pts)
    den = sum((t - mt) ** 2 for t, _ in pts)
    return 3600 * sum((t - mt) * (v - mv) for t, v in pts) / den if den else None


def pct(xs, p):
    if not xs:
        return None
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(len(xs) * p / 100))]


def fmt(v, nd=1, unit=""):
    return "n/a" if v is None else f"{v:.{nd}f}{unit}"


class Verdict:
    """The result of one job: status PASS / WARN / FAIL, the first error lines, the numbers, the files."""

    def __init__(self, lane, name, minutes=0.0):
        self.lane, self.name, self.minutes = lane, name, minutes
        self.status, self.errors, self.notes, self.metrics, self.shots, self.hourly = "PASS", [], [], {}, [], []

    def fail(self, msg):
        self.status = "FAIL"
        self.errors.append(msg)

    def warn(self, msg):
        if self.status == "PASS":
            self.status = "WARN"
        self.notes.append(msg)

    def to_json(self):
        return self.__dict__

    @staticmethod
    def from_json(d):
        v = Verdict(d["lane"], d["name"], d.get("minutes", 0))
        v.__dict__.update(d)
        return v


# ------------------------------------------------------------------ PC lane: the client sessions
KINDS = {
    # kind: (weight in job-hours, description)
    "lod-fly-32": 3.0, "lod-fly-16": 3.0, "sp-defaults": 2.0, "sp-heavy": 2.0, "village": 2.0, "mp-defaults": 2.0, "dims": 1.0, "deep": 1.0, "hdr": 0.5,
}
HEAVY_ENV = {"MC_OPT_LOD": "on", "MC_OPT_LOD_DISTANCE": "128", "MC_OPT_LOD_SEED": "on", "MC_OPT_LOD_QUALITY": "balanced"}


def schedule(hours, slots=3, smoke_minutes=None):
    """[(slot, kind, minutes)]: the kinds by weight over the slots (longest first onto the least loaded slot)."""
    total_w = sum(KINDS.values())
    scale = hours * slots / total_w
    jobs = sorted(((k, max(5.0, w * scale * 60) if smoke_minutes is None else smoke_minutes) for k, w in KINDS.items()), key=lambda j: -j[1])
    load = [0.0] * slots
    out = []
    for k, m in jobs:
        s = load.index(min(load))
        load[s] += m
        out.append((s, k, m))
    return sorted(out, key=lambda j: (j[0], -j[2]))


def gpu_mem_mb(pid):
    """Dedicated GPU memory of a process in MB (the Windows `GPU Process Memory` counter); None where it is not available."""
    if os.name != "nt":
        return None
    try:
        r = subprocess.run(["typeperf", rf"\GPU Process Memory(pid_{pid}*)\Dedicated Usage", "-sc", "1"], capture_output=True, text=True, timeout=30)
        import csv
        rows = [row for row in csv.reader(r.stdout.splitlines()) if len(row) >= 2 and row[0][:1].isdigit()]
        if not rows:
            return None
        return sum(float(x) for x in rows[-1][1:] if re.fullmatch(r"[\d.]+", x.strip())) / 1048576
    except Exception:
        return None


def handle_count(pid):
    if os.name != "nt":
        return None
    try:
        r = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Process -Id {pid}).HandleCount"], capture_output=True, text=True, timeout=30)
        return int(r.stdout.strip())
    except Exception:
        return None


def dir_mb(p):
    n = 0
    for dp, _, fs in os.walk(p):
        for f in fs:
            try:
                n += os.path.getsize(os.path.join(dp, f))
            except OSError:
                pass
    return n / 1048576


class PhaseTail:
    """Incremental reader of `MC_PHASE_LOG` rows (`t_ms frame screen dim chunks dirty compiled total portal started age x y z`): frame times, hitches, position."""

    def __init__(self, path):
        self.path, self.off, self.last_t, self.dts = Path(path), 0, None, []
        self.hitch = {h: 0 for h in HITCHES}
        self.frames = 0
        self.last = None
        self.all_dts = []

    def poll(self):
        """The rows since the last call -> (frames, p50, p99, hitch counts of this window); updates `last`."""
        try:
            with open(self.path, "rb") as f:
                f.seek(self.off)
                data = f.read()
        except OSError:
            return None
        end = data.rfind(b"\n") + 1
        self.off += end
        dts, h = [], {k: 0 for k in HITCHES}
        for line in data[:end].decode("utf-8", "replace").splitlines():
            p = line.split()
            if len(p) < 4:
                continue
            try:
                t = float(p[0])
            except ValueError:
                continue
            if self.last_t is not None and t >= self.last_t:
                dt = t - self.last_t
                dts.append(dt)
                for k in HITCHES:
                    if dt > k:
                        h[k] += 1
                        self.hitch[k] += 1
            self.last_t = t
            self.frames += 1
            try:
                self.last = {"dim": int(p[3]), "chunks": int(p[4]), "x": float(p[-3]), "y": float(p[-2]), "z": float(p[-1]), "screen": p[2]}
            except (ValueError, IndexError):
                pass
        self.all_dts.extend(dts[:: max(1, len(dts) // 400)] if len(dts) > 400 else dts)
        return len(dts), pct(dts, 50), pct(dts, 99), h


class Child:
    """soak_integrated.Child: a process whose output goes to a log and a list of lines (for the small logs: the server's, the bots')."""

    def __new__(cls, *a, **k):
        import soak_integrated as si
        return si.Child(*a, **k)


class LogChild:
    """A client process: its output goes to the log file; only counters, the markers the harness waits for, the problem lines and the last `[lod-ttd]` line are kept
    (a client prints thousands of `[lod-*]` lines an hour: nothing here may grow with them)."""

    def __init__(self, cmd, log, env=None, stdin=False):
        import collections
        import bgproc
        self.f = open(log, "w", encoding="utf-8", errors="replace")
        self.n = 0
        self.logged_in = self.ended_err = self.left = False
        self.port = None
        self.village = None
        self.problems, self.problem_n = [], 0
        self.ttd = None
        self.tail = collections.deque(maxlen=60)
        self.p = bgproc.popen_background(cmd, stdin=subprocess.PIPE if stdin else None, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace", env=env)
        self.t = threading.Thread(target=self._read, daemon=True)
        self.t.start()

    def _read(self):
        for line in self.p.stdout:
            self.n += 1
            self.f.write(line)
            if self.n % 50 == 0:
                self.f.flush()
            self.tail.append(line)
            if not line.startswith("[lod-cards]"):
                self._scan(line)

    def _scan(self, line):
        if line.startswith("[lod-ttd]"):
            self.ttd = line
            return
        if "[net] logged in:" in line:
            self.logged_in = True
        elif "[client] left the world" in line:
            self.left = True
        elif "[client] the integrated server ended with an error" in line:
            self.ended_err = True
        elif "Local game hosted on port" in line:
            m = re.search(r"Local game hosted on port (\d+)", line)
            self.port = int(m.group(1)) if m else self.port
        elif "nearest village is at" in line:
            m = re.search(r"nearest village is at \[(-?\d+), ~, (-?\d+)\]", line)
            if m:
                self.village = (int(m.group(1)), int(m.group(2)))
        if PROBLEM.search(line) or LOD_ERR.search(line):
            self.problem_n += 1
            if len(self.problems) < 300:
                self.problems.append((time.time(), line.strip()[:300]))

    def send(self, line):
        try:
            self.p.stdin.write(line + chr(10))
            self.p.stdin.flush()
        except OSError:
            pass

    def stop(self):
        import soak_integrated as si
        si.kill_tree(self.p)
        self.t.join(timeout=5)
        self.f.close()


def job_spec_env(kind, rd, view):
    env = {"MC_BG_FPS": "30", "MC_NO_FOCUS": "1", "MC_STDIN_CHAT": "1", "MC_AUTO_RESPAWN": "1", "MC_SCRIPT_DEAD_OK": "1", "RUST_BACKTRACE": "1", "MC_LOD_LOG": "1",
           "MC_LAN_HOST": "127.0.0.1"}
    if kind in ("lod-fly-32", "lod-fly-16", "sp-heavy", "hdr", "village-heavy"):
        env.update(HEAVY_ENV)
    if rd:
        env["MC_OPT_RENDER_DISTANCE"] = str(rd)
        env["MC_INTEGRATED_VIEW"] = str(view or rd)
        if rd > 16:
            env["MC_OPT_EXTENDED_VIEW_DISTANCE"] = "on"
    if kind == "hdr":
        env["MC_OPT_HDR"] = "on"
    return env


def spec_text(x, y, z, warm, fly, speed, yaw):
    k = {"x": x, "y": y, "z": z, "warm": warm, "spin": 0, "fly": fly, "speed": speed, "flyyaw": yaw, "yaw": yaw, "pitch": 8, "steady": 1, "tail": 0, "daytime": 6000, "clear": 1}
    return "".join(f"{a}={b}\n" for a, b in k.items())


def with_shots(steps, total_ticks, shot_dir, n=4):
    """`shot:` steps at 1/(n+1) ... n/(n+1) of the script."""
    marks = [int(total_ticks * (i + 1) / (n + 1)) for i in range(n)]
    out, t, mi = [], 0, 0
    for s in steps:
        out.append(s)
        m = re.match(r"(wait|keys):(?:[^,]*,)?(\d+)$", s)
        t += int(m.group(2)) if m else 1
        if mi < len(marks) and t >= marks[mi] and not s.startswith("leave"):
            out += [f"shot:{shot_dir / f'shot-{mi + 1}.png'}", "wait:6"]
            mi += 1
    return out


class PcJob:
    """One client session set (restarted after a crash) of a kind; the monitor loop and the verdict."""

    def __init__(self, kind, minutes, slot, a, base):
        self.kind, self.minutes, self.slot, self.a = kind, minutes, slot, a
        self.out = base / "pc" / f"{slot}-{kind}"
        self.work = Path(a.scratch) / f"{slot}-{kind}"  # worlds, the LOD cache, the phase logs: big, on the scratch drive
        self.seed = a.seed + sum(map(ord, kind))
        self.rng = random.Random(self.seed)
        self.v = Verdict("pc", kind, minutes)
        self.series, self.problems, self.runs = [], [], []
        self.rd = {"lod-fly-32": 32, "lod-fly-16": 16, "sp-heavy": 16, "hdr": 16}.get(kind)
        self.bots = None
        self.server = None
        self.deadline = 0.0
        self._dts = []

    # --- starting the pieces
    def exes(self):
        d = Path(self.a.bin_dir)
        return d / f"mc-client{EXE}", d / f"mc_serve{EXE}", d / f"mc_bot{EXE}"

    def launch(self, run, left_s):
        client, serve, bot = self.exes()
        jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
        game = self.work / "game"
        game.mkdir(parents=True, exist_ok=True)
        (game / "options.txt").write_text("pauseOnLostFocus:false\ndifficulty:3\n")
        env = dict(os.environ, **job_spec_env(self.kind, self.rd, self.rd))
        phase = self.work / f"phase-{run}.log"
        phase.unlink(missing_ok=True)
        env["MC_PHASE_LOG"] = str(phase)
        cmd = [str(client), "--jar", str(jar), "--gameDir", str(game), "--username", NAME, "--no-tips", "--width", "960", "--height", "540"]
        ticks = int(left_s * 20 * 0.93)
        shots = self.out / "shots"
        shots.mkdir(exist_ok=True)
        kind = self.kind
        flight = kind.startswith("lod-fly")
        world_seed = self.seed
        tall = ":tall" if kind == "deep" else ""
        first = run == 1
        if kind == "dims":
            save = game / "saves" / "P7"
            if first:
                shutil.rmtree(save, ignore_errors=True)
                subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "p7portal", str(save)], check=True, cwd=ROOT)
            cmd += ["--integrated", str(save)]
        elif kind == "mp-defaults":
            if self.server is None or self.server.p.poll() is not None:
                self.start_server(serve, jar)
            cmd += ["--connect", f"127.0.0.1:{self.port}"]
        elif first:
            cmd += ["--open", f"new:{world_seed}:cheats{tall}"]
        else:
            cmd += ["--integrated", str(game / "saves" / f"Preview {world_seed}")]
        if flight:
            # a new stretch of land for every run: the start moves 30 000 blocks along the route each time
            yaw = [-90.0, 0.0, 90.0, 180.0][(self.seed + run) % 4]
            x0 = 40.0 + 30000 * (run - 1) * (1 if yaw in (90.0,) else 0)
            z0 = 40.0 + 30000 * (run - 1) * (1 if yaw in (0.0,) else 0)
            warm = 400
            spec = self.out / f"spec-{run}.txt"
            spec.write_text(spec_text(x0, 150.0, z0, warm, max(200, ticks - warm), self.a.fly_speed, yaw))
            env["MC_BENCH_SPEC"] = str(spec)
            ages = [40 + warm + int((ticks - warm) * f) for f in (0.15, 0.4, 0.65, 0.9)]
            env["MC_SHOT_AGES"] = ",".join(f"{t}:{shots / f'fly-r{run}-{i + 1}.png'}" for i, t in enumerate(ages))
        else:
            import soak_integrated as si
            steps = ["wait:40"] + ["look:180,0", "keys:f,45", "wait:80"] * max(1, ticks // 130) + ["wait:40", "leave"] if kind == "dims" else si.script_steps(self.rng, ticks, publish_at=int(ticks * 0.3) if (first and self.a.bots and kind not in ("mp-defaults", "dims") and bot.exists()) else None)
            steps = with_shots(steps, ticks, shots)
            script = self.out / f"script-{run}.txt"
            script.write_text("\n".join(steps))
            cmd += ["--do", "@" + str(script)]
        log = self.out / f"client-{run}.log"
        return LogChild(cmd, log, env=env, stdin=True), phase

    @property
    def port(self):
        return self.a.port_base + 10 * self.slot

    def start_server(self, serve, jar):
        sdir = self.work / "serve"
        (sdir / "files").mkdir(parents=True, exist_ok=True)
        ops = [x for i in range(1, self.a.bots + 1) for x in ("--op", f"SoakBot{i}")]
        self.server = Child([str(serve), "--seed", str(self.seed), "--port", str(self.port), "--view", "10", "--op", NAME, *ops, "--jar", str(jar), "--world", str(sdir / "world"),
                             "--files", str(sdir / "files"), "--host", "127.0.0.1"], self.out / "server.log", env=dict(os.environ, MC_TICKSTAT="60"))
        t0 = time.time()
        while "Done." not in self.server.text() and time.time() < t0 + 240 and self.server.p.poll() is None:
            time.sleep(0.5)

    def start_bots(self, port, left_s):
        _, _, bot = self.exes()
        if self.bots is not None or not self.a.bots or not bot.exists():
            return
        self.bots = Child([str(bot), "--host", "127.0.0.1", "--port", str(port), "--bots", str(self.a.bots), "--prefix", "SoakBot", "--seed", str(self.seed), "--minutes", f"{max(1.0, left_s / 60 - 0.5):.1f}"],
                          self.out / "bots.log")

    # --- the controllers of the special kinds (one console line now and then)
    def console(self, c, now_s):
        import soak_integrated as si
        k = self.kind
        if k == "village":
            if getattr(self, "village", None) is None:
                if c.village:
                    self.village = c.village
                    return f"tp {NAME} {self.village[0]} 90 {self.village[1]}"
                self.asked = getattr(self, "asked", 0) + 1
                if self.asked % 4 == 1:
                    return "locate village"
                if self.asked % 4 == 0:  # (none within 1600 blocks: look elsewhere)
                    return f"tp {NAME} {self.rng.randint(-1500, 1500)} 120 {self.rng.randint(-1500, 1500)}"
                return None
            x, z = self.village
            near = lambda: f"{x + self.rng.randint(-12, 12)} 80 {z + self.rng.randint(-12, 12)}"  # noqa: E731
            return self.rng.choice([f"tp {NAME} {x} 90 {z}", "time set 13000", "time set 0", "time set 18000", "weather rain 600", "weather thunder 300", "weather clear 100",
                                    f"summon zombie {near()}", f"summon zombie {near()}", f"summon skeleton {near()}", f"summon creeper {near()}", f"summon iron_golem {near()}",
                                    f"give {NAME} 276 1 0", f"give {NAME} 261 1 0", f"gamemode {self.rng.choice([0, 0, 1])} {NAME}"])
        if k == "dims":
            last = self.phase.last if self.phase else None
            if not last:
                return None
            if last["dim"] == -1:
                self.in_nether = getattr(self, "in_nether", 0) + 1
                return f"kill {NAME}" if self.in_nether >= 3 else None
            self.in_nether = 0
            return f"tp {NAME} 263.5 70 241.5 180 0"
        if k == "deep":
            y = self.rng.choice([-100, -60, -20, 30, 120, 200])
            if self.rng.random() < 0.4:
                return f"tp {NAME} {self.rng.randint(-2000, 2000)} {y} {self.rng.randint(-2000, 2000)}"
            return si.console_line(self.rng)
        return si.console_line(self.rng)

    # --- the loop
    def run(self):
        a, v = self.a, self.v
        self.out.mkdir(parents=True, exist_ok=True)
        shutil.rmtree(self.work, ignore_errors=True)
        self.work.mkdir(parents=True, exist_ok=True)
        client, serve, bot = self.exes()
        for f in (client, ROOT / "vendor-private" / "1.6.4" / "client.jar") + ((serve,) if self.kind == "mp-defaults" else ()):
            if not Path(f).exists():
                v.fail(f"missing {f}")
                return v
        start = time.time()
        budget = self.minutes * 60
        hard_end = start + budget + 300
        self.deadline = start + budget
        series_f = open(self.out / "series.jsonl", "w")
        self.phase = None
        console_text_seen = 0
        try:
            run = 0
            while time.time() < start + budget - 30 and run < 8:
                run += 1
                c, phase = self.launch(run, start + budget - time.time())
                self.phase = PhaseTail(phase)
                self.runs.append({"run": run, "pid": c.p.pid, "t0": int(time.time() - start)})
                logged_in, early = False, False
                run_t0 = time.time()
                nxt_event = None
                nxt_sample = time.time() + a.sample
                seen = 0
                n_sample = 0
                while c.p.poll() is None and time.time() < hard_end:
                    now = time.time()
                    if not logged_in and c.logged_in:
                        logged_in = True
                        nxt_event = now + 20
                        if self.kind == "mp-defaults":
                            self.start_bots(self.port, start + budget - now)
                    if logged_in and not self.kind.startswith("lod-fly") and now >= nxt_event and now < self.deadline:
                        line = self.console(c, now - start)
                        if line:
                            c.send(line)
                        nxt_event = now + self.rng.uniform(4, 14)
                    if self.kind not in ("mp-defaults", "dims") and self.bots is None and a.bots and logged_in:
                        if c.port:
                            self.start_bots(c.port, start + budget - now)
                    if now >= nxt_sample:
                        nxt_sample = now + a.sample
                        n_sample += 1
                        new = c.problems[seen:]
                        seen = len(c.problems)
                        for ts, l in new:
                            self.problems.append((int(ts - start), run, l))
                        fr = self.phase.poll()
                        self.nofr = 0 if (fr and fr[0]) else getattr(self, 'nofr', 0) + a.sample
                        if self.nofr >= max(150, 3 * a.sample) and not getattr(self, 'frozen', False):
                            self.frozen = True
                            v.fail(f'run {run}: no frame for {self.nofr:.0f} s at {int(now - start)} s (frozen)')
                        if now - run_t0 < 90 and fr:  # (the world loading is not a hitch of the soak)
                            self.phase.all_dts.clear()
                            fr = (fr[0], fr[1], fr[2], {k: 0 for k in HITCHES})
                        row = {"t": int(now - start), "run": run, "rss": si_rss(c.p.pid), "vram": gpu_mem_mb(c.p.pid), "handles": handle_count(c.p.pid) if n_sample % 5 == 1 else None,
                               "lines": c.n, "problems": len(new), "problem_total": c.problem_n}
                        if fr and fr[0]:
                            row.update(frames=fr[0], p50=fr[1], p99=fr[2], h100=fr[3][100], h250=fr[3][250], h1000=fr[3][1000])
                        if self.phase.last:
                            row.update({k: self.phase.last[k] for k in ("dim", "chunks", "x", "y", "z")})
                        if n_sample % 5 == 1:
                            row["lodcache_mb"] = round(dir_mb(self.work / "game" / "lodcache"), 1)
                        if self.server is not None:
                            row["server_rss"] = si_rss(self.server.p.pid)
                        if c.ttd:
                            f = c.ttd.split()
                            kv = {f[i]: int(f[i + 1]) for i in range(1, len(f) - 1, 2) if f[i + 1].lstrip("-").isdigit()}
                            row.update({"lod_resident": kv.get("resident"), "lod_view_waiting": kv.get("view_waiting"), "lod_queued": kv.get("queued")})
                        series_f.write(json.dumps(row) + "\n")
                        series_f.flush()
                        print(f"[pc {self.slot}-{self.kind}] {row['t']} s rss {row['rss']} vram {fmt(row['vram'], 0)} p99 {fmt(row.get('p99'), 1)} ms dim {row.get('dim')} problems {len(self.problems)}", flush=True)
                    if c.ended_err and now > start + 5:
                        time.sleep(3)
                        early = True
                        break
                    time.sleep(0.5)
                code = c.p.poll()
                hung = code is None and not early
                c.stop()
                self.runs[-1].update(code=code, t1=int(time.time() - start), hung=hung)
                self._dts += self.phase.all_dts
                for ts, l in c.problems[seen:]:
                    self.problems.append((int(ts - start), run, l))
                self.problem_total = getattr(self, "problem_total", 0) + c.problem_n
                if hung:
                    v.warn(f"run {run}: the script / flight was still going {hard_end - self.deadline:.0f} s after the deadline of {budget / 60:.0f} min (slower than 20 ticks a second): killed")
                done_ok = code == 0 and (c.left or self.kind.startswith("lod-fly"))
                if done_ok:
                    break
                if code not in (0, None):
                    v.fail(f"run {run}: exit code {code} after {int(time.time() - start)} s")
                if self.kind == "mp-defaults":
                    break
                if time.time() < start + budget - 60:
                    time.sleep(2)
        finally:
            series_f.close()
            if self.bots is not None:
                self.bots.stop()
            if self.server is not None:
                self.server.stop()
        self.judge(time.time() - start)
        if not self.a.keep_worlds:
            shutil.rmtree(self.work, ignore_errors=True)
        return v

    def judge(self, elapsed):
        v, a = self.v, self.a
        v.minutes = round(elapsed / 60, 1)
        rows = [json.loads(l) for l in (self.out / "series.jsonl").read_text().splitlines() if l.strip()]
        v.shots = sorted(str(p) for p in (self.out / "shots").glob("*.png"))
        crashes = [p for p in self.problems if re.search(r"panicked at|Game crashed|unexpected exception|not ported|DEVICE_LOST|stack overflow|fatal runtime", p[2], re.I)]
        lod = [p for p in self.problems if p not in crashes and LOD_ERR.search(p[2])]
        other = [p for p in self.problems if p not in crashes and p not in lod]
        for p in crashes[:6]:
            v.fail(f"[{p[0]} s, run {p[1]}] {p[2]}")
        for p in (lod + other)[:6]:
            v.warn(f"[{p[0]} s, run {p[1]}] {p[2]}")
        if elapsed < self.minutes * 60 * 0.85 and v.status != "FAIL":
            v.fail(f"the job ended after {elapsed / 60:.1f} of {self.minutes:.0f} min without an error line (see the runs: {self.runs})")
        m = v.metrics
        m["runs"] = self.runs
        m["problem_lines"] = getattr(self, "problem_total", len(self.problems))
        pts = lambda k: [(r["t"], r[k]) for r in rows if r.get(k) is not None]  # noqa: E731
        m["rss_slope_mb_h"] = slope_per_hour(pts("rss"))
        m["vram_slope_mb_h"] = slope_per_hour(pts("vram"))
        m["rss_max_mb"] = max((r["rss"] for r in rows if r.get("rss")), default=None)
        m["vram_max_mb"] = max((r["vram"] for r in rows if r.get("vram")), default=None)
        m["handles_last"] = next((r["handles"] for r in reversed(rows) if r.get("handles")), None)
        m["p50_ms"] = pct(self._dts, 50)
        m["p99_ms"] = pct(self._dts, 99)
        m["hitch"] = {f">{k} ms": sum(r.get(f"h{k}", 0) for r in rows) for k in HITCHES}
        cache = [r["lodcache_mb"] for r in rows if r.get("lodcache_mb") is not None]
        m["lodcache_mb_max"] = max(cache, default=None)
        budget = 2048 if self.kind in ("lod-fly-32", "lod-fly-16", "sp-heavy", "hdr") else None
        if budget and cache and max(cache) > budget * 1.15:
            v.fail(f"the LOD cache reached {max(cache):.0f} MB, over its budget of {budget} MB (+15 %)")
        m["lod_view_waiting_max"] = max((r["lod_view_waiting"] for r in rows if r.get("lod_view_waiting") is not None), default=None)
        waiting = [r for r in rows if r.get("lod_view_waiting")]
        m["lod_view_waiting_share"] = round(len(waiting) / max(1, sum(1 for r in rows if r.get("lod_resident") is not None)), 2)
        slope_limit = a.rss_slope_limit
        s = m["rss_slope_mb_h"]
        if s is not None and elapsed > 1800 and s > slope_limit:
            v.fail(f"RSS grows {s:.0f} MB/h (limit {slope_limit:.0f})")
        if m["vram_slope_mb_h"] is not None and elapsed > 1800 and m["vram_slope_mb_h"] > a.vram_slope_limit:
            v.fail(f"VRAM grows {m['vram_slope_mb_h']:.0f} MB/h (limit {a.vram_slope_limit:.0f})")
        if m["hitch"][">1000 ms"] > max(3, elapsed / 1800):
            v.warn(f"{m['hitch']['>1000 ms']} frames over 1 s")
        if self.kind in ("dims",) and rows:
            dims = {r.get("dim") for r in rows if "dim" in r}
            m["dims_seen"] = sorted(d for d in dims if d is not None)
            if len(dims) < 2:
                v.warn("the player never changed dimension (portal walk missed)")
        if self.kind == "deep" and rows:
            ys = [r["y"] for r in rows if "y" in r]
            m["y_range"] = [min(ys), max(ys)] if ys else None
        # hours table
        by_h = {}
        for r in rows:
            by_h.setdefault(r["t"] // 3600, []).append(r)
        for h, rs in sorted(by_h.items()):
            v.hourly.append({"hour": h, "rss": rs[-1].get("rss"), "vram": rs[-1].get("vram"), "p99": pct([r["p99"] for r in rs if r.get("p99") is not None], 50),
                             "h250": sum(r.get("h250", 0) for r in rs), "problems": sum(r.get("problems", 0) for r in rs), "chunks": rs[-1].get("chunks"), "lod_resident": rs[-1].get("lod_resident")})


def si_rss(pid):
    import soak_integrated as si
    return si.rss_mb(pid)


def pc_lane(a, base, verdicts):
    """Runs the schedule: one thread per slot, each runs its jobs in turn."""
    plan = schedule(a.hours, a.slots, a.smoke_minutes if a.smoke else None)
    print("[soak-night] PC schedule:", [(s, k, round(m)) for s, k, m in plan], flush=True)
    lock = threading.Lock()

    def slot_thread(slot):
        for s, kind, minutes in plan:
            if s != slot:
                continue
            job = PcJob(kind, minutes, slot, a, base)
            try:
                v = job.run()
            except Exception as e:  # a harness bug must not stop the other jobs
                v = job.v
                v.fail(f"harness error: {type(e).__name__}: {e}")
            with lock:
                verdicts.append(v)
                (base / "pc" / "verdicts.json").write_text(json.dumps([x.to_json() for x in verdicts if x.lane == "pc"], indent=1, default=str))
    ths = [threading.Thread(target=slot_thread, args=(s,), daemon=True) for s in range(a.slots)]
    for i, t in enumerate(ths):
        t.start()
        time.sleep(20 * i)  # (the gate lets the sessions in one after the other; the loads start staggered)
    for t in ths:
        t.join()


# ------------------------------------------------------------------ VM side (runs on the VM: `vm-side`)
def check_world(world):
    """(problems, stats) of a world folder: level.dat, every region file's header and a sample of its chunks, the players' files."""
    probs, st = [], {"regions": 0, "chunks": 0}
    ld = world / "level.dat"
    try:
        data = gzip.decompress(ld.read_bytes())
        if not data.startswith(b"\x0a") or b"Data" not in data[:64]:
            probs.append("level.dat: not an NBT compound with Data")
    except Exception as e:
        probs.append(f"level.dat unreadable: {e}")
    for reg in sorted(world.glob("**/region/*.mca")):
        st["regions"] += 1
        try:
            raw = reg.read_bytes()
        except OSError as e:
            probs.append(f"{reg.name}: {e}")
            continue
        if len(raw) < 8192:
            if len(raw) not in (0,):
                probs.append(f"{reg.relative_to(world)}: {len(raw)} bytes (under the header)")
            continue
        if len(raw) % 4096:
            probs.append(f"{reg.relative_to(world)}: size {len(raw)} is not a multiple of 4096")
        offs = [(struct.unpack(">I", b"\x00" + raw[4 * i:4 * i + 3])[0], raw[4 * i + 3]) for i in range(1024)]
        sample = 0
        for i, (o, n) in enumerate(offs):
            if o == 0 and n == 0:
                continue
            st["chunks"] += 1
            if o < 2 or n == 0 or (o + n) * 4096 > len(raw):
                probs.append(f"{reg.relative_to(world)}: chunk {i} points outside the file (offset {o}, sectors {n}, size {len(raw)})")
                continue
            if sample < 16 and i % 61 == 0:
                sample += 1
                ln, comp = struct.unpack(">IB", raw[o * 4096:o * 4096 + 5])
                body = raw[o * 4096 + 5:o * 4096 + 4 + ln]
                try:
                    if ln + 4 > n * 4096 or ln < 2:
                        raise ValueError(f"length {ln} for {n} sectors")
                    if comp == 2:
                        zlib.decompress(body)
                    elif comp == 1:
                        gzip.decompress(body)
                    elif body[:4] != b"\x28\xb5\x2f\xfd":  # (our own chunk store may write zstd: only its frame magic is checked here)
                        raise ValueError(f"unknown compression {comp}")
                except Exception as e:
                    probs.append(f"{reg.relative_to(world)}: chunk {i} does not decompress: {e}")
    for pf in sorted((world / "players").glob("*.dat")):
        try:
            gzip.decompress(pf.read_bytes())
        except Exception as e:
            probs.append(f"players/{pf.name}: {e}")
    return probs, st


def read_tickstat(text):
    """[(mean, p99, max, players, memory_kb)] of the `[tickstat]` windows."""
    out = []
    for m in re.finditer(r"\[tickstat\] \d+ ticks, mean ([\d.]+) ms, p95 [\d.]+ ms, p99 ([\d.]+) ms, max ([\d.]+) ms; (\d+) players; memory (\d+) kB", text):
        out.append((float(m.group(1)), float(m.group(2)), float(m.group(3)), int(m.group(4)), int(m.group(5))))
    return out


def vm_longhaul(a, out, work, verdicts):
    import soak_serve as ss
    bindir = Path(a.vm_bin)
    v = Verdict("vm", "longhaul", a.vm_minutes)
    verdicts.append(v)
    wdir = work / "longhaul"
    shutil.rmtree(wdir, ignore_errors=True)
    t_end = time.time() + a.vm_minutes * 60
    t0 = time.time()
    cycle = 0
    series, prev_chunks, port = [], 0, a.port
    rng = random.Random(a.seed)
    bots_seq = [12, 16, 20, 24]
    while time.time() < t_end - 60:
        cycle += 1
        bots = bots_seq[(cycle - 1) % len(bots_seq)]
        length = min(a.cycle_min * 60, t_end - time.time() - 30)
        hard = cycle % 4 == 0
        ops = [x for i in range(bots) for x in ("--op", f"Bot{i + 1}")]
        s = ss.Server(bindir, wdir, port, ["--max", str(bots + 4), "--seed", str(a.seed), *ops], env={"MC_TICKSTAT": "60"}, name=f"server-{cycle}")
        try:
            s.wait_ready()
        except SystemExit as e:
            v.fail(f"cycle {cycle}: {e}")
            break
        if cycle == 1:
            s.cmd("gamerule doDaylightCycle false")
            s.cmd("time set 13000")
        stop = threading.Event()

        def noise():
            r = random.Random(a.seed + cycle)
            while not stop.wait(r.uniform(8, 25)):
                victim = f"Bot{r.randrange(bots) + 1}"
                try:
                    s.cmd(r.choice(["save-all", f"kick {victim} soak kick", "say soak noise", "list", f"tell {victim} hi", "save-off", "save-on"]))
                except OSError:
                    return
        th = threading.Thread(target=noise, daemon=True)
        th.start()
        try:
            o = ss.bot(bindir, out, port, f"Bot", bots, length / 60, seed=a.seed + cycle, extra=["--portal", "--churn"], timeout=length + 240)
        except Exception as e:  # noqa: BLE001
            o = ""
            v.warn(f"cycle {cycle}: bot run: {e}")
        stop.set()
        th.join(timeout=5)
        alive = s.p.poll() is None
        if not alive:
            v.fail(f"cycle {cycle}: mc_serve died during the bots (rc {s.p.returncode})")
        text = s.text()
        ts = read_tickstat(text)
        for mean, p99, mx, pl, mem in ts:
            series.append({"t": int(time.time() - t0), "cycle": cycle, "mean": mean, "p99": p99, "max": mx, "players": pl, "mem_kb": mem})
        bad = [l for l in text.splitlines() if BOT_BAD.search(l)]
        for l in bad[:4]:
            v.fail(f"cycle {cycle}: {l[:200]}")
        if hard and alive:
            s.p.kill()
            s.p.wait()
            s.log.close()
            rc = "kill -9"
        else:
            rc = s.stop()
            if rc != 0:
                v.fail(f"cycle {cycle}: stop exited {rc}")
        probs, st = check_world(wdir / "world")
        (out / "integrity.log").open("a").write(f"cycle {cycle} ({rc}, {bots} bots): {st} {probs[:5]}\n")
        for p in probs[:5]:
            (v.warn if hard else v.fail)(f"cycle {cycle} integrity after {rc}: {p}")
        if st["chunks"] < prev_chunks * 0.98 and not hard:
            v.fail(f"cycle {cycle}: the world shrank: {st['chunks']} chunks after {prev_chunks}")
        prev_chunks = max(prev_chunks, st["chunks"]) if not hard else prev_chunks
        # the reload: a restart over this world takes two bots in (that is the next cycle's start, checked by its Bot sessions)
        sess = re.findall(r"^Bot\d+: sessions (\d+)", o, re.M)
        if not sess:
            v.warn(f"cycle {cycle}: no bot summary lines")
        else:
            timeouts = sum(int(x) for x in re.findall(r"respawn_timeouts (\d+)", o))
            if timeouts:
                v.warn(f"cycle {cycle}: {timeouts} respawn timeouts (a dead bot got no respawn)")
            tot = v.metrics.setdefault("bots", {"sessions": 0, "deaths": 0, "disconnects": 0, "connect_fails": 0})
            for k in tot:
                tot[k] += sum(int(x) for x in re.findall(rf"\b{k} (\d+)", o))
        print(f"[vm longhaul] cycle {cycle}: {bots} bots, {rc}, chunks {st['chunks']}, {len(probs)} integrity problems", flush=True)
    m = v.metrics
    m["cycles"] = cycle
    m["tick_mean_ms_max"] = max((r["mean"] for r in series), default=None)
    m["tick_p99_ms_max"] = max((r["p99"] for r in series), default=None)
    m["slow_windows_over_50ms"] = sum(1 for r in series if r["mean"] > 50)
    m["mem_mb_max"] = max((r["mem_kb"] for r in series), default=0) // 1024
    # memory slope over the soak: per cycle the first window after the restart is the baseline, so the slope is taken on the cycle maxima
    per = {}
    for r in series:
        per[r["cycle"]] = max(per.get(r["cycle"], 0), r["mem_kb"])
    m["mem_mb_per_cycle"] = {c: per[c] // 1024 for c in sorted(per)}
    m["mem_slope_mb_h_within_cycles"] = [slope_per_hour([(r["t"], r["mem_kb"] / 1024) for r in series if r["cycle"] == c]) for c in sorted(per)][:6]
    for hr in sorted({r["t"] // 3600 for r in series}):
        rs = [r for r in series if r["t"] // 3600 == hr]
        v.hourly.append({"hour": hr, "tick_mean": round(statistics.fmean(r["mean"] for r in rs), 2), "tick_p99": max(r["p99"] for r in rs), "mem_mb": max(r["mem_kb"] for r in rs) // 1024})
    if m["slow_windows_over_50ms"] > max(2, len(series) // 20):
        v.warn(f"{m['slow_windows_over_50ms']} of {len(series)} tickstat windows have a mean tick over 50 ms (the server cannot hold 20 TPS)")
    (out / "longhaul-series.json").write_text(json.dumps(series))


def vm_presets(a, out, work, verdicts):
    import soak_serve as ss
    bindir = Path(a.vm_bin)
    reg = (ROOT / "crates/mc-settings/src/registry.rs").read_text()
    block = re.search(r"const WORLDGEN_PRESETS: &\[\(&str, &str\)\] = &\[(.*?)\n\];", reg, re.S).group(1)
    presets = re.findall(r'\("([a-z0-9.\-]+)", "', block)
    v = Verdict("vm", "presets", a.vm_minutes)
    verdicts.append(v)
    per = max(1.0, a.preset_minutes)
    t_end = time.time() + a.vm_minutes * 60
    port = a.port + 5
    rows = []
    if a.max_presets:
        presets = presets[:a.max_presets]
    for i, p in enumerate(presets):
        if time.time() + per * 60 > t_end and not a.smoke:
            break
        wdir = work / f"preset-{p}"
        shutil.rmtree(wdir, ignore_errors=True)
        wdir.mkdir(parents=True)
        (wdir / "server.properties").write_text(f"worldgen=true\nworldgen-preset={p}\nlevel-seed={a.seed + i}\nonline-mode=false\n")
        s = ss.Server(bindir, wdir, port, ["--max", "10", "--seed", str(a.seed + i), *[x for k in range(6) for x in ("--op", f"Pb{k + 1}")]], env={"MC_TICKSTAT": "30"}, name="server")
        res = {"preset": p}
        try:
            s.wait_ready(timeout=420)
            o = ss.bot(bindir, out, port, "Pb", 6, per, seed=a.seed + i, extra=["--no-kill"], timeout=per * 60 + 240)
            alive = s.p.poll() is None
            text = s.text()
            ts = read_tickstat(text)
            res.update(ticks_mean_max=max((r[0] for r in ts), default=None), p99_max=max((r[1] for r in ts), default=None), mem_mb=max((r[4] for r in ts), default=0) // 1024)
            if not alive:
                v.fail(f"{p}: mc_serve died (rc {s.p.returncode})")
            bad = [l for l in text.splitlines() if BOT_BAD.search(l) or "(worldgen)" in l and re.search(r"error|unknown|failed", l, re.I)]
            for l in bad[:2]:
                v.fail(f"{p}: {l[:200]}")
            sessions = re.findall(r"sessions (\d+)", o)
            if not sessions:
                v.fail(f"{p}: no bot joined")
            rc = s.stop() if alive else s.p.returncode
            if rc != 0:
                v.fail(f"{p}: stop exited {rc}")
            probs, st = check_world(wdir / "world")
            res.update(chunks=st["chunks"], integrity=len(probs))
            for pr in probs[:2]:
                v.fail(f"{p}: {pr}")
            if st["chunks"] == 0:
                v.fail(f"{p}: no chunk was saved")
        except SystemExit as e:
            v.fail(f"{p}: {e}")
        finally:
            s.kill()
            shutil.rmtree(wdir / "world", ignore_errors=True)  # (disk: a preset world is only a check)
        rows.append(res)
        print(f"[vm presets] {p}: {res}", flush=True)
    v.metrics["presets_run"] = len(rows)
    v.metrics["presets_total"] = len(presets)
    v.metrics["table"] = rows
    if len(rows) < len(presets):
        v.warn(f"only {len(rows)} of {len(presets)} presets fitted into the time")


def vm_agent(a, out, work, verdicts):
    v = Verdict("agent", "mc-agent", a.vm_minutes)
    verdicts.append(v)
    bindir = Path(a.vm_bin)
    root = work / "agent-root"
    shutil.rmtree(root, ignore_errors=True)
    agent, soak, serve = bindir / "mc-agent", bindir / "agent_soak", bindir / "mc_serve"
    port, sport = a.port + 20, a.port + 21
    env = dict(os.environ)

    def sh(*cmd, **kw):
        return subprocess.run([str(c) for c in cmd], capture_output=True, text=True, env=env, timeout=120, **kw)
    r = sh(agent, "install", "--no-systemd", "--root", root, "--port", port, "--server-port", sport, "--from", serve)
    if r.returncode != 0:
        v.fail(f"mc-agent install: {r.stdout[-300:]} {r.stderr[-300:]}")
        return
    build = root / "builds" / "soak-1"
    build.mkdir(parents=True, exist_ok=True)
    shutil.copy2(serve, build / "mc_serve")
    cur = root / "builds" / "current"
    if cur.is_symlink() or cur.exists():
        cur.unlink()
    os.symlink("soak-1", cur)
    code = re.search(r"\b([0-9A-Z]{4}-[0-9A-Z]{4})\b", sh(agent, "pair", "--root", root).stdout)
    if not code:
        v.fail("mc-agent pair printed no code")
        return
    alog = open(out / "agent.log", "wb")
    ap = subprocess.Popen([str(agent), "run", "--root", str(root), "--port", str(port)], stdout=alog, stderr=subprocess.STDOUT, env=env)
    time.sleep(3)
    if ap.poll() is not None:
        v.fail(f"mc-agent run ended at once (rc {ap.returncode}): {(out / 'agent.log').read_text(errors='replace')[-400:]}")
        return
    samples = []
    stop = threading.Event()

    def proc_info(pid):
        try:
            st = Path(f"/proc/{pid}/status").read_text()
            rss = int(re.search(r"VmRSS:\s+(\d+)", st).group(1)) // 1024
            thr = int(re.search(r"Threads:\s+(\d+)", st).group(1))
            fds = len(os.listdir(f"/proc/{pid}/fd"))
            return rss, thr, fds
        except Exception:
            return None, None, None

    def children(pid):
        try:
            return [int(x) for x in Path(f"/proc/{pid}/task/{pid}/children").read_text().split()]
        except Exception:
            return []

    def sampler():
        t0 = time.time()
        while not stop.wait(a.sample):
            rss, thr, fds = proc_info(ap.pid)
            kids = children(ap.pid)
            srss = sum((proc_info(k)[0] or 0) for k in kids)
            du = subprocess.run(["du", "-sk", str(root)], capture_output=True, text=True).stdout.split()
            samples.append({"t": int(time.time() - t0), "rss": rss, "threads": thr, "fds": fds, "server_rss": srss or None, "disk_mb": int(du[0]) // 1024 if du else None,
                            "log_kb": (out / "agent.log").stat().st_size // 1024})
    th = threading.Thread(target=sampler, daemon=True)
    th.start()
    key = out / "agent-soak.key"
    cmd = [str(soak), "--addr", f"127.0.0.1:{port}", "--key", str(key), "--code", code.group(1), "--minutes", str(a.vm_minutes - 1), "--seed", str(a.seed), "--max-mb", str(a.agent_max_mb)]
    dl = open(out / "agent_soak.log", "wb")
    try:
        d = subprocess.run(cmd, stdout=dl, stderr=subprocess.STDOUT, timeout=a.vm_minutes * 60 + 600)
        rc = d.returncode
    except subprocess.TimeoutExpired:
        rc = None
        v.fail("agent_soak did not end in time")
    stop.set()
    th.join(timeout=5)
    alive = ap.poll() is None
    log = (out / "agent_soak.log").read_text(errors="replace")
    fails = [l for l in log.splitlines() if l.startswith("[op]") and " FAIL " in l]
    for l in fails[:6]:
        v.fail(l[:240])
    if len(fails) > 6:
        v.notes.append(f"... and {len(fails) - 6} more failing ops")
    last = [l for l in log.splitlines() if l.startswith("[agent_soak]")][-1:] or ["(no summary line)"]
    v.metrics["driver"] = last[0]
    v.metrics["driver_rc"] = rc
    v.metrics["counts"] = [l[8:] for l in log.splitlines() if l.startswith("[count]")]
    if rc not in (0, None) and not fails:
        v.fail(f"agent_soak exited {rc}: {log[-300:]}")
    if not alive:
        v.fail(f"mc-agent died during the soak (rc {ap.returncode})")
    agent_log = (out / "agent.log").read_text(errors="replace")
    for l in agent_log.splitlines():
        if re.search(r"panicked|stack overflow", l):
            v.fail("agent log: " + l[:200])
            break
    pts = lambda k: [(s["t"], s[k]) for s in samples if s.get(k) is not None]  # noqa: E731
    v.metrics.update(rss_slope_mb_h=slope_per_hour(pts("rss")), fd_slope_per_h=slope_per_hour(pts("fds")), thread_slope_per_h=slope_per_hour(pts("threads")),
                     disk_slope_mb_h=slope_per_hour(pts("disk_mb")), log_kb_last=samples[-1]["log_kb"] if samples else None, rss_max_mb=max((s["rss"] or 0 for s in samples), default=None),
                     fds_max=max((s["fds"] or 0 for s in samples), default=None))
    if (v.metrics["fd_slope_per_h"] or 0) > 20 and a.vm_minutes >= 30:
        v.fail(f"agent fds grow {v.metrics['fd_slope_per_h']:.0f}/h")
    if (v.metrics["rss_slope_mb_h"] or 0) > 20 and a.vm_minutes >= 30:
        v.fail(f"agent RSS grows {v.metrics['rss_slope_mb_h']:.0f} MB/h")
    for hr in sorted({s["t"] // 3600 for s in samples}):
        rs = [s for s in samples if s["t"] // 3600 == hr]
        v.hourly.append({"hour": hr, "rss": rs[-1]["rss"], "fds": rs[-1]["fds"], "threads": rs[-1]["threads"], "disk_mb": rs[-1]["disk_mb"], "log_kb": rs[-1]["log_kb"]})
    (out / "agent-series.json").write_text(json.dumps(samples))
    try:  # stop the server the driver may have left running, then the agent
        if alive:
            ap.terminate()
            ap.wait(timeout=60)
    except Exception:
        ap.kill()
    alog.close()
    shutil.rmtree(root / "servers", ignore_errors=True)


def cmd_vm_side(a):
    out = Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    work = Path(a.work)
    work.mkdir(parents=True, exist_ok=True)
    verdicts = []
    jobs = {"longhaul": vm_longhaul, "presets": vm_presets, "agent": vm_agent}
    todo = [j for j in a.jobs.split(",") if j]
    ths = []
    for j in todo:
        o = out / j
        o.mkdir(exist_ok=True)

        def run(j=j, o=o):
            try:
                jobs[j](a, o, work, verdicts)
            except Exception as e:  # noqa: BLE001
                import traceback
                traceback.print_exc()
                v = Verdict("agent" if j == "agent" else "vm", j)
                v.fail(f"harness error: {type(e).__name__}: {e}")
                verdicts.append(v)
        t = threading.Thread(target=run, daemon=True)
        t.start()
        ths.append(t)
        time.sleep(5)
    for t in ths:
        t.join()
    (out / "verdicts.json").write_text(json.dumps([v.to_json() for v in verdicts], indent=1, default=str))
    bad = [v for v in verdicts if v.status == "FAIL"]
    print(f"VM-SIDE {'FAILED' if bad else 'OK'}: " + ", ".join(f"{v.name} {v.status}" for v in verdicts))
    return 1 if bad else 0


# ------------------------------------------------------------------ the VM job from the PC
def vm_lane(a, base, verdicts):
    import remote
    dest = base / "vm"
    dest.mkdir(parents=True, exist_ok=True)
    try:
        sha = remote.snapshot_commit()
        name = remote.snapname_for_cwd()
        import vm_disk
        vm = remote.resolve_vm(a.vm, name, "test", 15, False, False, False, vm_disk.wait_s())  # (the soak itself needs little: the build target dir is the bulk)
        remote.sync(vm, [sha])
        tag = base.name
        tgt = f"$HOME/mcwt/target-{name}-soaknight"
        out, work = f"$HOME/mcwt/soak-night-{tag}", f"$HOME/mcwt/soak-night-work-{tag}"
        minutes = a.vm_minutes_eff
        jobs = ",".join(j for j in ("longhaul", "presets", "agent") if j in a.vm_jobs)
        body = (f"cargo build --release -p mc-server -p mc-agent --bins --features mc-server/perf-layer --target-dir \"{tgt}\" 2>&1 | tail -5\n"
                f"rm -rf \"{out}\" \"{work}\"; mkdir -p \"{out}\"\n"
                f"python3 -I tools/scripts/soak_night.py vm-side --vm-bin \"{tgt}/release\" --out \"{out}\" --work \"{work}\" --jobs {jobs} --vm-minutes {minutes} "
                f"--cycle-min {a.cycle_min} --preset-minutes {a.preset_minutes} --max-presets {a.max_presets} --seed {a.seed} --port {a.vm_port} --sample {a.vm_sample} {'--smoke' if a.smoke else ''}\n"
                f"rc=$?\nrm -rf \"{work}\" \"{tgt}/release/deps\" \"{tgt}/release/incremental\"\nexit $rc\n")
        remote.JOB_MAX_WAIT_S = int(minutes * 60 + 4 * 3600)
        job, rc = remote.run(vm, "soak", name, sha, body, {"MCR_JOB_MAX_WAIT_S": str(remote.JOB_MAX_WAIT_S)})
        remote.scp_from(vm, f"mcwt/soak-night-{tag}", dest, recursive=True)
        (dest / "job.txt").write_text(f"vm {vm} job {job} rc {rc} sha {sha}\n")
        vf = next(dest.glob("**/verdicts.json"), None)
        if vf is None:
            v = Verdict("vm", "vm-job")
            v.fail(f"the VM job on {vm} left no verdicts.json (rc {rc}); log: U:/mcwt/reports/{job}.log or the job dir on the VM")
            verdicts.append(v)
        else:
            verdicts.extend(Verdict.from_json(d) for d in json.loads(vf.read_text()))
    except SystemExit as e:
        v = Verdict("vm", "vm-job")
        v.fail(f"the VM lane could not run: {e}")
        verdicts.append(v)
    except Exception as e:  # noqa: BLE001
        v = Verdict("vm", "vm-job")
        v.fail(f"the VM lane harness failed: {type(e).__name__}: {e}")
        verdicts.append(v)


# ------------------------------------------------------------------ SUMMARY.md
def summary(base, verdicts, args_line):
    L = [f"# Soak night {base.name}", "", f"Command: `{args_line}`", "", "| lane | job | verdict | min | RSS MB/h | VRAM MB/h | p99 ms | hitches >250 ms | notes |", "|---|---|---|---|---|---|---|---|---|"]
    for v in sorted(verdicts, key=lambda v: (v.lane, v.name)):
        m = v.metrics
        h = m.get("hitch") or {}
        first = (v.errors or v.notes or [""])[0][:90].replace("|", "/")
        L.append(f"| {v.lane} | {v.name} | **{v.status}** | {v.minutes} | {fmt(m.get('rss_slope_mb_h'), 0)} | {fmt(m.get('vram_slope_mb_h'), 0)} | {fmt(m.get('p99_ms'), 1)} | {h.get('>250 ms', 'n/a')} | {first} |")
    for v in sorted(verdicts, key=lambda v: (v.lane, v.name)):
        L += ["", f"## {v.lane}: {v.name}: {v.status}", ""]
        for e in v.errors[:10]:
            L.append(f"- FAIL {e}")
        for e in v.notes[:10]:
            L.append(f"- note {e}")
        m = {k: x for k, x in v.metrics.items() if k not in ("runs", "table")}
        L.append("- numbers: " + ", ".join(f"{k} {json.dumps(x) if not isinstance(x, float) else round(x, 2)}" for k, x in m.items()))
        if v.metrics.get("runs"):
            L.append("- client runs: " + "; ".join(f"#{r['run']} exit {r.get('code')} {r['t0']}-{r.get('t1')} s" + (" (hung, killed)" if r.get("hung") else "") for r in v.metrics["runs"]))
        if v.metrics.get("table"):
            L += ["", "| preset | chunks | tick mean max ms | p99 max ms | mem MB | integrity |", "|---|---|---|---|---|---|"]
            for r in v.metrics["table"]:
                L.append(f"| {r['preset']} | {r.get('chunks')} | {fmt(r.get('ticks_mean_max'), 1)} | {fmt(r.get('p99_max'), 1)} | {r.get('mem_mb')} | {r.get('integrity')} |")
        if v.hourly:
            keys = list(v.hourly[0].keys())
            L += ["", "| " + " | ".join(keys) + " |", "|" + "---|" * len(keys)]
            for r in v.hourly:
                L.append("| " + " | ".join("" if r.get(k) is None else (f"{r[k]:.1f}" if isinstance(r[k], float) else str(r[k])) for k in keys) + " |")
        for s in v.shots[:6]:
            L.append(f"- screenshot: {s}")
    (base / "SUMMARY.md").write_text("\n".join(L) + "\n", encoding="utf-8")
    bad = [v for v in verdicts if v.status == "FAIL"]
    print(f"SOAK-NIGHT {'FAILED' if bad else 'OK'}: {len(verdicts)} jobs, {len(bad)} failed; {base / 'SUMMARY.md'}")
    return 1 if bad else 0


def cmd_run(a):
    base = Path(a.out) if a.out else Path(f"U:/mcwt/reports/soak-night-{datetime.date.today().isoformat()}")
    base.mkdir(parents=True, exist_ok=True)
    (base / "pc").mkdir(exist_ok=True)
    a.scratch = a.scratch or f"D:/mc-offload/scratch/soak-night-{base.name}"
    lanes = set(a.lanes.split(","))
    a.vm_jobs = {"longhaul", "presets"} if "vm" in lanes else set()
    if "agent" in lanes:
        a.vm_jobs.add("agent")
    if a.smoke:
        a.hours = a.smoke_minutes * 3 / 60 * 1.1
    a.vm_minutes_eff = a.vm_minutes or (a.smoke_minutes * 3 if a.smoke else a.hours * 60)
    a.cycle_min = a.cycle_min if not a.smoke else max(2.0, a.smoke_minutes / 2)
    a.preset_minutes = a.preset_minutes if not a.smoke else 0.4
    a.max_presets = a.max_presets or (5 if a.smoke else 0)
    verdicts = []
    ths = []
    if a.vm_jobs:
        t = threading.Thread(target=vm_lane, args=(a, base, verdicts), daemon=True)
        t.start()
        ths.append(t)
    if "pc" in lanes:
        pc_lane(a, base, verdicts)
    for t in ths:
        t.join()
    return summary(base, verdicts, " ".join(["soak_night.py"] + sys.argv[1:]))


def cmd_plan(a):
    for s, k, m in schedule(a.hours, a.slots, a.smoke_minutes if a.smoke else None):
        print(f"slot {s}: {k:12s} {m:6.0f} min")
    print(f"VM lane: longhaul (cycles of {a.cycle_min} min, 12/16/20/24 bots, every 4th restart kill -9), presets ({a.preset_minutes} min each), agent: {a.hours} h")
    return 0


def cmd_summarize(a):
    base = Path(a.out)
    vs = []
    for f in base.glob("**/verdicts.json"):
        vs += [Verdict.from_json(d) for d in json.loads(f.read_text())]
    return summary(base, vs, "soak_night.py summarize")


def main(argv):
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for n in ("run", "plan", "vm-side", "summarize"):
        p = sub.add_parser(n)
        p.add_argument("--hours", type=float, default=14.0)
        p.add_argument("--slots", type=int, default=3)
        p.add_argument("--smoke", action="store_true", help="every job a few minutes (the dry run)")
        p.add_argument("--smoke-minutes", type=float, default=4.0)
        p.add_argument("--seed", type=int, default=7)
        p.add_argument("--sample", type=float, default=60.0, help="seconds between the samples")
        p.add_argument("--cycle-min", type=float, default=30.0)
        p.add_argument("--preset-minutes", type=float, default=6.0)
        p.add_argument("--max-presets", type=int, default=0)
        p.add_argument("--out")
        if n == "run":
            p.add_argument("--bin-dir", default=str(ROOT / "target" / "cross" / "dist"), help="mc-client.exe, mc_serve.exe, mc_bot.exe (cross_build.py --extra-exe mc_bot.exe)")
            p.add_argument("--vm", default="auto")
            p.add_argument("--lanes", default="pc,vm,agent")
            p.add_argument("--bots", type=int, default=2)
            p.add_argument("--scratch", default=None, help="worlds / LOD caches / phase logs of the PC jobs (default D:/mc-offload/scratch/soak-night-<date>); deleted per job")
            p.add_argument("--keep-worlds", action="store_true")
            p.add_argument("--port-base", type=int, default=25800)
            p.add_argument("--vm-port", type=int, default=25590)
            p.add_argument("--vm-minutes", type=float, default=0.0, help="the VM lane's length (default: --hours)")
            p.add_argument("--vm-sample", type=float, default=60.0)
            p.add_argument("--fly-speed", type=float, default=1.0, help="blocks a tick of the lod-fly jobs")
            p.add_argument("--rss-slope-limit", type=float, default=400.0, help="MB/h of client RSS growth that fails a job (after 30 min)")
            p.add_argument("--vram-slope-limit", type=float, default=400.0)
            p.add_argument("--agent-max-mb", type=int, default=24)
        if n == "vm-side":
            p.add_argument("--vm-bin", required=True)
            p.add_argument("--work", required=True)
            p.add_argument("--jobs", default="longhaul,presets,agent")
            p.add_argument("--vm-minutes", type=float, default=20.0)
            p.add_argument("--port", type=int, default=25590)
            p.add_argument("--agent-max-mb", type=int, default=24)
    a = ap.parse_args(argv)
    if a.cmd == "vm-side":
        a.vm = None
    return {"run": cmd_run, "plan": cmd_plan, "vm-side": cmd_vm_side, "summarize": cmd_summarize}[a.cmd](a)


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
