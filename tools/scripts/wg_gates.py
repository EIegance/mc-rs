"""wg_gates.py - the perf and size gates and the band-edge fuzzers of the taller and deeper world (world gen project, WG-D9).

  python -I tools/scripts/wg_gates.py [size|perf|fuzz|client|all] [--check] [--quick]
                                      [--seeds N] [--steps M] [--from SEED]          (fuzz: the core fuzzer's run size)
                                      [--renderer gl|vulkan] [--rounds N] [--no-build] (client)

  size    the region-file budgets as a test (tests/wg_d9_size.rs): an untouched tall world costs <= +3 % of the same world with the vanilla
          bounds and stores no deep band, a mined deep section 1-3 KB, tall mountains <= +50 %. Prints the numbers (--nocapture).
  perf    the chunk load and server tick gates (examples/wg_gates.rs): vanilla bounds against a tall world with the bands asleep, awake at
          y 300 and y -60, and the load of the bands. Instructions on Linux (perf_event_open), else wall time; --check exits 1 over a limit.
  fuzz    the fuzzers: random edits, pistons, fluids, falling blocks, explosions, entities, band sleep / wake and save / load cycles at the
          band edges (tests/wg_d9_fuzz.rs; light = a fixed point and = a world loaded from the files, saved == loaded, pristine deep
          regenerates, no panic) and the same edit stream through protocol v2 into a client (client store == server).
          `--seeds 24 --steps 250` is the two-minute hunt; a failure names its seed (`--from SEED` replays it).
  client  frame cost, tall against vanilla: the same seed served by mc_serve with `worldgen-height` vanilla and tall, the Rust client
          connects, stands at y 100 and turns (MC_BENCH_SPEC), the frame log's CPU and GPU ms per frame. Needs the client jar, a window
          system, and builds client + mc-server release (--no-build skips it). The window is a background one (bgproc), never focused.
  all     size, perf, fuzz (not client: it opens a window).
"""
import argparse
import os
import shutil
import socket
import statistics
import subprocess
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import bgproc  # noqa: E402
import testpar  # noqa: E402

# the client gate's limits (tall / vanilla, medians of the frame log's per-frame medians); the plan: "client frame cost tall vs vanilla".
# D6 measured GL cpu_total 0.440 -> 0.435 ms and GPU 0.504 -> 0.506 ms, Vulkan cpu_total 0.262 -> 0.282 ms; WG-D9 (3 rounds, GL, this PC) 0.395 -> 0.403 ms and 0.524 -> 0.533 ms.
CLIENT_CPU_LIMIT = 1.10
CLIENT_GPU_LIMIT = 1.10


def cargo(args, env_extra=None, cwd=ROOT):
    env = testpar.cargo_env()
    env.update(env_extra or {})
    print("+ cargo " + " ".join(args), flush=True)
    return subprocess.run([testpar.cargo_exe(env), *args], cwd=cwd, env=env).returncode


def size(a):
    return cargo(["test", "-p", "mc-core", "--release", "--test", "wg_d9_size", "--", "--nocapture", "--test-threads=1"])


def perf(a):
    extra = (["--check"] if a.check else []) + (["--quick"] if a.quick else []) + (["--rounds", str(a.rounds)] if a.rounds else [])
    return cargo(["run", "--release", "-p", "mc-core", "--example", "wg_gates", "--", *extra])


def fuzz(a):
    env = {"WG_FUZZ_SEEDS": str(a.seeds or (2 if a.quick else 8)), "WG_FUZZ_STEPS": str(a.steps or (120 if a.quick else 250)), "WG_FUZZ_FROM": str(a.start)}
    rc = cargo(["test", "-p", "mc-core", "--release", "--test", "wg_d9_fuzz", "--", "--nocapture"], env)
    env = {"WG_FUZZ_CLIENT_STEPS": str(20 if a.quick else 60), "WG_FUZZ_CLIENT_SEED": str(a.start if a.start else 0xD9)}
    return rc or cargo(["test", "-p", "client", "--release", "random_edit_stream", "--", "--nocapture"], env)


# ---- the client gate

def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    port = s.getsockname()[1]
    s.close()
    return port


class Proc:
    """A child whose output is collected on a thread and written to a log."""

    def __init__(self, cmd, log, cwd=None, env=None, stdin=False):
        self.log = Path(log).open("w", encoding="utf-8", errors="replace")
        self.lines = []
        self.p = bgproc.popen_background(cmd, cwd=cwd, env=env, stdin=subprocess.PIPE if stdin else None, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, errors="replace")
        self.t = threading.Thread(target=self._read, daemon=True)
        self.t.start()

    def _read(self):
        for line in self.p.stdout:
            self.lines.append(line)
            self.log.write(line)
            self.log.flush()

    def wait_for(self, marker, timeout):
        end = time.time() + timeout
        while time.time() < end:
            if any(marker in l for l in self.lines):
                return True
            if self.p.poll() is not None:
                return any(marker in l for l in self.lines)
            time.sleep(0.1)
        return False

    def stop(self):
        if self.p.poll() is None:
            if os.name == "nt":
                subprocess.run(["taskkill", "/T", "/F", "/PID", str(self.p.pid)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            else:
                self.p.kill()
        self.t.join(timeout=5)
        self.log.close()


def parse_frames(path):
    """{column: median} over the rendered frames of a frame log after the first third (as walk_bench.parse_log)."""
    names, rows = None, []
    for l in Path(path).read_text(encoding="utf-8").splitlines():
        if l.startswith("names "):
            names = ["(wall)"] + l[len("names "):].split()
        elif names and l[:1].isdigit():
            rows.append([float(v) for v in l.split()[1:]])
    out = {}
    if names:
        steady = rows[len(rows) // 3:]
        k = names.index("cpu_total")
        p90 = sorted(r[k] for r in steady)[int(len(steady) * 0.9)] if steady else 0.0
        steady = [r for r in steady if r[k] >= p90 * 0.5] or steady
        for k, n in enumerate(names):
            vals = [r[k] for r in steady if len(r) > k]
            if vals:
                out[n] = statistics.median(vals)
    return out


def client(a):
    exe = ".exe" if os.name == "nt" else ""
    if not a.no_build:
        rc = cargo(["build", "--release", "-p", "client", "-p", "mc-server"])
        if rc:
            return rc
    client_exe = ROOT / "target" / "release" / f"mc-client{exe}"
    serve_exe = ROOT / "target" / "release" / f"mc_serve{exe}"
    jar = ROOT / "vendor-private" / "1.6.4" / "client.jar"
    for f in (client_exe, serve_exe, jar):
        if not f.exists():
            print(f"missing {f}", file=sys.stderr)
            return 2
    work = ROOT / "run" / f"wg-gates-client-{os.getpid()}"
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    seed, view = 4242, 8
    spec = work / "spec.txt"
    spec.write_text("".join(f"{k}={v}\n" for k, v in {"x": 8.5, "y": 100.0, "z": 8.5, "warm": 900 if not a.quick else 400, "spin": 300 if not a.quick else 200, "fly": 0}.items()))
    rounds = (a.rounds or (3 if not a.quick else 1)) + 1  # (round 0 only makes the world: its terrain is generated while the client stands there)
    results = {"vanilla": [], "tall": []}
    try:
        for rnd in range(rounds):
            # the order of the two variants alternates, so that a load drift does not favour one
            for variant in (["vanilla", "tall"] if rnd % 2 == 0 else ["tall", "vanilla"]):
                vdir = work / variant
                (vdir / "game").mkdir(parents=True, exist_ok=True)
                port = free_port()
                (vdir / "server.properties").write_text(
                    "\n".join(["server-ip=127.0.0.1", f"server-port={port}", "online-mode=false", f"level-seed={seed}", f"view-distance={view}", "spawn-monsters=false",
                               "spawn-animals=false", "spawn-npcs=false", "allow-nether=false", "gamemode=1", "difficulty=0", "worldgen=true", f"worldgen-height={variant}", ""]),
                    encoding="utf-8")
                opts = {"music": "0.0", "sound": "0.0", "pauseOnLostFocus": "false", "bobView": "false", "guiScale": "0", "particles": "0", "fancyGraphics": "true",
                        "ao": "2", "clouds": "true", "fpsLimit": "0", "enableVsync": "false", "fullscreen": "false", "viewDistance": "1"}
                (vdir / "game" / "options.txt").write_text("".join(f"{k}:{v}\n" for k, v in opts.items()), encoding="utf-8")
                server = Proc([str(serve_exe), "--files", str(vdir), "--world", str(vdir / "world"), "--port", str(port), "--seed", str(seed), "--view", str(view)], vdir / f"server{rnd}.log", stdin=True)
                frames = vdir / f"frames{rnd}.log"
                frames.unlink(missing_ok=True)
                try:
                    if not server.wait_for("Listening on", 600):
                        print("the server did not start:\n" + "".join(server.lines[-20:]), file=sys.stderr)
                        return 2
                    env = {**os.environ, "MC_BENCH_SPEC": str(spec), "MC_FRAME_LOG": str(frames), "MC_NO_FOCUS": "1", "MC_GPU_TIMER": "1", "MC_GFX_FPS_LIMIT": "unlimited"}
                    if a.renderer == "vulkan":
                        env["MC_GFX_RENDERER"] = "vulkan"
                    cmd = [str(client_exe), "--jar", str(jar), "--gameDir", str(vdir / "game"), "--username", "WgGates", "--no-tips", "--connect", f"127.0.0.1:{port}", "--width", "854", "--height", "480"]
                    c = Proc(cmd, vdir / f"client{rnd}.log", env=env)
                    try:
                        c.p.wait(timeout=1500)
                    except subprocess.TimeoutExpired:
                        pass
                    finally:
                        c.stop()
                    if not frames.exists():
                        print(f"{variant}: no frame log:\n" + "".join(c.lines[-20:]), file=sys.stderr)
                        return 2
                    m = parse_frames(frames)
                    if rnd > 0:
                        results[variant].append(m)
                    print(f"round {rnd}{' (warm-up, not counted)' if rnd == 0 else ''} {variant:8s} cpu_total {m.get('cpu_total', 0):.3f} ms  gpu {m.get('#gpu_us', 0) / 1000:.3f} ms  wall {m.get('(wall)', 0):.3f} ms", flush=True)
                finally:
                    try:
                        server.p.stdin.write("stop\n")
                        server.p.stdin.flush()
                        server.p.wait(timeout=60)
                    except Exception:
                        pass
                    server.stop()
    finally:
        shutil.rmtree(work, ignore_errors=True)
    med = {v: {k: statistics.median([r.get(k, 0.0) for r in rs]) for k in ("cpu_total", "#gpu_us", "(wall)")} for v, rs in results.items()}
    rc = 0
    for label, key, limit, scale in (("CPU (cpu_total)", "cpu_total", CLIENT_CPU_LIMIT, 1.0), ("GPU (#gpu_us)", "#gpu_us", CLIENT_GPU_LIMIT, 1000.0)):
        v, t = med["vanilla"][key] / scale, med["tall"][key] / scale
        ratio = t / v if v else 0.0
        ok = ratio <= limit or not v
        rc |= 0 if ok else 1
        print(f"{'ok  ' if ok else 'FAIL'} client {label}: vanilla bounds {v:.3f} ms, tall {t:.3f} ms = {ratio:.3f} x (limit {limit:.2f})")
    return rc if a.check else 0


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("what", nargs="?", default="all", choices=("size", "perf", "fuzz", "client", "all"))
    ap.add_argument("--check", action="store_true", help="exit 1 when a number breaks its limit")
    ap.add_argument("--quick", action="store_true")
    ap.add_argument("--rounds", type=int, default=0)
    ap.add_argument("--seeds", type=int, default=0)
    ap.add_argument("--steps", type=int, default=0)
    ap.add_argument("--from", dest="start", type=int, default=1)
    ap.add_argument("--renderer", choices=("gl", "vulkan"), default="gl")
    ap.add_argument("--no-build", action="store_true")
    a = ap.parse_args()
    steps = {"size": [size], "perf": [perf], "fuzz": [fuzz], "client": [client], "all": [size, perf, fuzz]}[a.what]
    rc = 0
    for f in steps:
        r = f(a)
        rc = rc or (r or 0)
    return rc


if __name__ == "__main__":
    sys.exit(main())
