"""P7-2 (playtest 7): the hitbox-edge placement cases of check_p8_6_inside.py (`edge_*`) on a DEDICATED server over a latency-injecting TCP proxy,
with the ORIGINAL client (tools/screens/NetShot.java) and the Rust client, against the same `mc_serve`. What is compared is the behaviour,
not tick for tick (two processes, a network between): setbacks (the server's `[move]` lines: MC_TRACE_MOVE=1 prints each packet-13 teleport
and each "moved wrongly"), the player's position jumps, the held stack's course (a prediction the server refuses puts a block back), the
last blocks beside / under the player, and stretches where keys are held but the body does not move (frozen input).

    python -I tools/scripts/check_p7_2_net.py [--cases edge_e31,...] [--delays 0,50,100,150] [--jitter 5] [--clients original,rust] [--no-build]

The test windows stay in the background (the original through STARTF_USESHOWWINDOW|SW_SHOWNOACTIVATE and a NetShot that never locks the mouse,
the Rust client with MC_NO_FOCUS=1). Output: run/p72/<case>-<delay>-<client>/ and one summary line per run (written to run/p72/summary.txt).
"""
import argparse
import math
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import bgproc  # noqa: E402
import check_multiplayer as cm  # noqa: E402
import check_p8_6_inside as h  # noqa: E402
import latency_proxy  # noqa: E402
import screens  # noqa: E402
import setup_reference as s  # noqa: E402

RUN = Path(os.environ.get("P72_RUN", ROOT / "run" / "p72"))
EXE_S = ".exe" if os.name == "nt" else ""
SERVER = ROOT / "target" / "release" / f"mc_serve{EXE_S}"
CLIENT = ROOT / "target" / "release" / f"mc-client{EXE_S}"
NAME = h.NAME
_CP = []


class FileProc:
    """A game window started through bgproc (the original client on the hidden desktop: no pipes, so its output goes to a file)."""

    def __init__(self, cmd, log, cwd=None, env=None):
        self.path = log
        self.fh = open(log, "w", encoding="utf-8", errors="replace")
        self.p = bgproc.popen_background(cmd, cwd=cwd, env=env, stdout=self.fh, stderr=subprocess.STDOUT)

    def text(self):
        try:
            return self.path.read_text(encoding="utf-8", errors="replace")
        except OSError:
            return ""

    def wait_for(self, marker, timeout):
        end = time.time() + timeout
        while time.time() < end:
            if marker in self.text():
                return True
            if self.p.poll() is not None:
                return marker in self.text()
            time.sleep(0.2)
        return False

    def stop(self):
        if self.p.poll() is None:
            self.p.kill()
        self.fh.close()


def world_dir(world):
    built = h.WORK / "worlds" / world
    if not built.exists():
        subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), world, str(built)], check=True)
    return built


def scene_for(case, go, port):
    """The scene text of NetShot: the case's inputs, `connect` and `go` instead of the pin and the commands."""
    text = h.scene_text(case)
    keep = [l for l in text.splitlines() if l.split("=", 1)[0] in ("username", "simkeys", "simlook", "simuse", "simfreeze")]
    return "\n".join(keep + [f"connect=127.0.0.1:{port}", f"go={Path(go).as_posix()}"]) + "\n"


def port_script(case, wait_extra=5):
    world, pin, sched, cmds = h.CASES[case]
    steps = ["untiltp:2", "untilitem:36", "wait:20"]
    n = len(sched)
    for k, (kk, yaw, pitch, use) in enumerate(sched, 1):
        nxt = sched[k][3] if k < n else 0
        a = f"act:{kk}/{yaw}/{pitch}/{nxt}"
        if k == 1:
            x, y, z, pyaw, ppitch, ground = pin
            a += f"/pin={x},{y},{z},{pyaw},{ppitch},{ground}"
        steps.append(a)
    steps += [f"wait:{wait_extra}", "quit"]
    return steps


def parse_kv(line):
    return dict(kv.split("=", 1) for kv in line.split() if "=" in kv)


def run_one(case, delay, jitter, client, build_tag=""):
    world, pin, sched, cmds = h.CASES[case]
    work = RUN / f"{case}-{delay}-{client}"
    shutil.rmtree(work, ignore_errors=True)
    (work / "game").mkdir(parents=True)
    screens.write_options(work / "game", dict(screens.BASE_OPTIONS))
    shutil.copytree(world_dir(world), work / "world")
    sport, pport = cm.free_port(), cm.free_port()
    env = dict(os.environ, MC_TRACE_MOVE="1")
    server = cm.Proc([str(SERVER), "--world", str(work / "world"), "--port", str(sport), "--seed", "3", "--view", "4", "--spawn-protection", "0", "--no-monsters"],
                     work / "server.log", cwd=work, stdin=True, env=env)
    proxy = None
    cl = None
    try:
        if not server.wait_for("Listening on", 600):
            return {"error": "server did not start: " + server.text()[-500:]}
        proxy = latency_proxy.LatencyProxy(pport, sport, delay, jitter).start()
        go = work / "go.txt"
        if client == "original":
            scene = work / "scene.txt"
            scene.write_text(scene_for(case, go, pport), encoding="utf-8")
            cmd = [str(s.JDK8 / "bin" / "java"), "-Xmx1G", f"-Djava.library.path={s.NATIVES}", f"-Doracle.mappings={screens.o.NESTED_TINY}", "-cp", _CP[0],
                   "screens.NetShot", str(scene), str(work / "game"), str(s.ASSETS / "virtual" / "legacy")]
            cl = FileProc(cmd, work / "client.log", cwd=work / "game")
            ready = "NETSHOT in world"
        else:
            script = work / "script.txt"
            script.write_text("\n".join(port_script(case)))
            cenv = dict(os.environ, MC_NO_FOCUS="1", MC_TRACE_P86="1", MC_SCRIPT_DEAD_OK="1", MC_BG_FPS="60")
            cmd = [str(CLIENT), "--jar", str(h.JAR), "--gameDir", str(work / "game"), "--username", NAME, "--no-tips", "--do", "@" + str(script),
                   "--connect", f"127.0.0.1:{pport}"]
            cl = FileProc(cmd, work / "client.log", env=cenv, cwd=ROOT)
            ready = "[client] spawned"
        if not cl.wait_for(ready, 300):
            return {"error": "client never in the world: " + cl.text()[-500:]}
        for c in ("gamerule doMobSpawning false", "gamerule doDaylightCycle false", "time set 6000", "weather clear"):
            server.send(c)
            time.sleep(0.2)
        time.sleep(4)
        x, y, z = pin[0], round(pin[1] - 1.62, 6), pin[2]
        server.send(f"tp {NAME} {x} {y} {z}")
        time.sleep(0.5)
        for c in cmds:
            server.send(c.lstrip("/"))
            time.sleep(0.3)
        time.sleep(3)
        if client == "original":
            go.write_text("go")
            ok = cl.wait_for("NETSHOT done", 240)
        else:
            end = time.time() + 240
            while time.time() < end and cl.p.poll() is None:
                time.sleep(0.5)
            ok = cl.p.poll() is not None
        time.sleep(1)
        return summarize(case, delay, client, server.text(), cl.text(), ok, sched)
    finally:
        if cl is not None:
            cl.stop()
        if proxy is not None:
            proxy.stop()
        server.stop()


def summarize(case, delay, client, server_log, client_log, finished, sched):
    ticks = []
    acts = 0
    for line in client_log.splitlines():
        if client == "original" and line.startswith("SIM s="):
            ticks.append(parse_kv(line))
        elif client == "rust":
            # (the first trace line after each scripted tick: the ticks before the script starts are not part of the case)
            if line.startswith("[client] step: act:"):
                acts += 1
            elif acts and line.startswith("[p86]") and len(ticks) < acts:
                ticks.append(parse_kv(line))
    # (the driver's own console `tp` is one handler teleport: not a setback)
    setbacks = max(0, len(re.findall(r"teleported back", server_log)) - 1)
    wrongly = len(re.findall(r"moved wrongly", server_log))
    pts = [(float(t["x"]), float(t["y"]), float(t["z"])) for t in ticks if "x" in t]
    jumps = sum(1 for a, b in zip(pts, pts[1:]) if math.dist(a, b) > 0.6)
    helds = [t.get("held", "?") for t in ticks]
    sizes = [int(m.group(1)) for m in (re.search(r"x(\d+)", x) for x in helds) if m]
    ups = sum(1 for a, b in zip(sizes, sizes[1:]) if b > a)
    downs = sum(1 for a, b in zip(sizes, sizes[1:]) if b < a)
    # live ticks that still hold keys but the body is where it was (the schedule's keys are per tick; the Rust trace starts at the first act)
    held_keys = [bool(k[0]) and "s" not in k[0] for k in sched]
    frozen, run = 0, 0
    for i in range(1, min(len(pts), len(held_keys))):
        if held_keys[i] and pts[i] == pts[i - 1] and ticks[i].get("ground") == "true":
            run += 1
            frozen = max(frozen, run)
        else:
            run = 0
    last = ticks[-1] if ticks else {}
    return {
        "case": case, "delay": delay, "client": client, "finished": finished, "ticks": len(ticks), "setbacks": setbacks, "wrongly": wrongly,
        "jumps": jumps, "held": f"{sizes[0] if sizes else '?'}->{sizes[-1] if sizes else '?'}", "held_up": ups, "held_down": downs,
        "held_course": "/".join(sorted(set(helds), key=helds.index)),
        "stuck_run": frozen, "end": (last.get("x"), last.get("y"), last.get("z")), "col": last.get("col"),
    }


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--cases", default="edge_e31,edge_e30,edge_e29,edge_e31j,edge_e31f,edge_e29s")
    ap.add_argument("--delays", default="0,50,100,150")
    ap.add_argument("--jitter", type=float, default=5.0)
    ap.add_argument("--clients", default="original,rust")
    ap.add_argument("--no-build", action="store_true")
    a = ap.parse_args()
    if not a.no_build:
        import testpar
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "mc-server"], cwd=ROOT, env=env, check=True)
    RUN.mkdir(parents=True, exist_ok=True)
    if "original" in a.clients:
        _CP.append(screens.compile_shot())
    out = []
    for case in a.cases.split(","):
        for delay in [int(d) for d in a.delays.split(",")]:
            for client in a.clients.split(","):
                r = run_one(case, delay, a.jitter if delay else 0.0, client)
                line = " ".join(f"{k}={v}" for k, v in r.items())
                print(line, flush=True)
                out.append(line)
                with open(RUN / "summary.txt", "a", encoding="utf-8") as f:
                    f.write(line + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
