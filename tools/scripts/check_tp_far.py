"""`/tp` far away (slice U1): the player and the camera are at the target at once, the world loads around them, and the chat line says
where to (`commands.tp.success.coordinates` = `Teleported %s to %.2f,%.2f,%.2f`, which the client's language loader turns into
`%s,%s,%s`: the Doubles come out as `Double.toString`, e.g. `20000.5,80.0,-20000.5`).

Three runs of the Rust client, each against a world with commands allowed (`tools/screens/build_world.py mp_net`: a stone floor around the
spawn, the rest generated):
  integrated  the single-player world on the integrated server (`--integrated DIR`, the default way to play): `/tp NAME 20000.5 80 -20000.5`
              typed as a chat line (the cheats world makes the owner an operator)
  sandbox     the legacy single-player world (`--sandbox --open play:tpfar`), the same line; kept for the release that keeps `--sandbox`
  server      the client against our `mc_serve` bound to 127.0.0.1 (the player is made an operator on the console first)
Neither run gets any input after the chat line: the `state` / `dump` steps only read. The camera (the `pos` of both) must be at the target
within 3 ticks of the command, the chat must have the exact line, and some ticks later the body must have fallen (it ticks: the chunk it
stands in was loaded around the new camera; a body that waits for a chunk nobody loads stays at its y for good).

Run: python -I tools/scripts/check_tp_far.py [--only integrated,sandbox,server] [--no-build]
Output: run/tp-far/<scenario>/{client.log,server.log}
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import check_multiplayer_net as m  # noqa: E402
import testpar  # noqa: E402
from check_multiplayer import Proc  # noqa: E402

TARGET = (20000.5, 80.0, -20000.5)
LINE = "Teleported {name} to 20000.5,80.0,-20000.5"
HARD_TIMEOUT = 240


def tp_steps(name, snap):
    """The scripted part: wait for the world, look, type the command, read the position after 3 ticks, 13 ticks and much later."""
    return [
        "wait:80", f"{snap}:before",
        f"say:/tp {name} {TARGET[0]} {TARGET[1]} {TARGET[2]}",
        "wait:2", f"{snap}:t3", "wait:10", f"{snap}:t13", "wait:200", f"{snap}:late", "quit",
    ]


def sandbox_states(text):
    """[before, t3, t13, late] camera positions (x, feet_y, z) of the `[tp] TAG pos x y z` lines of `MC_SANDBOX_PLAY=tp:X,Y,Z`."""
    got = {t: tuple(float(v) for v in (x, y, z)) for t, x, y, z in re.findall(r"\[tp\] (\w+) pos (-?[\d.]+) (-?[\d.]+) (-?[\d.]+)", text)}
    return [got.get(t) for t in ("before", "t3", "t13", "late")]


def check_positions(run_check, label, before, t3, t13, late, yoff=0.0):
    near = lambda p: abs(p[0] - TARGET[0]) < 0.01 and abs(p[2] - TARGET[2]) < 0.01
    run_check(not near(before), f"{label}: the player starts away from the target ({before})")
    run_check(near(t3), f"{label}: the camera is at the target 3 ticks after the command, no input ({t3})")
    run_check(near(t13), f"{label}: ... and 13 ticks after ({t13})")
    run_check(late is not None and near(late) and late[1] - yoff < TARGET[1] - 1.0, f"{label}: the world loaded around the player and its body ticked: it fell from y {TARGET[1]} ({late})")


def scenario_sandbox(a, results):
    name = "McTpSb"
    work = ROOT / "run" / "tp-far" / "sandbox"
    shutil.rmtree(work, ignore_errors=True)
    (work / "game" / "saves").mkdir(parents=True)
    (work / "game" / "options.txt").write_text("pauseOnLostFocus:false\n")
    subprocess.run([sys.executable, "-I", str(ROOT / "tools" / "screens" / "build_world.py"), "mp_net", str(work / "game" / "saves" / "tpfar")], check=True)
    exe = ".exe" if os.name == "nt" else ""
    cmd = [str(ROOT / "target" / "release" / f"mc-client{exe}"), "--jar", str(ROOT / "vendor-private" / "1.6.4" / "client.jar"),
           "--gameDir", str(work / "game"), "--username", name, "--no-tips", "--sandbox", "--open", "play:tpfar"]
    # (the sandbox has no `--do` script: `MC_SANDBOX_PLAY=tp:X,Y,Z` types the command at tick 40 and prints the camera, see game/play.rs)
    cl = Proc(cmd, work / "client.log", env={**os.environ, "MC_BG_FPS": "30", "MC_NO_FOCUS": "1", "MC_SANDBOX_PLAY": "tp:" + ",".join(str(v) for v in TARGET)})
    try:
        end = time.time() + HARD_TIMEOUT
        while cl.p.poll() is None and time.time() < end and "[tp] done" not in cl.text():
            time.sleep(0.3)
        timed_out = "[tp] done" not in cl.text()
        text = cl.text()
    finally:
        cl.stop()
    check = lambda c, w: (print(("ok      " if c else "FAILED  ") + w), results.append(c))
    check(not timed_out, "sandbox: the script ran to its end in time")
    if timed_out:
        print("client log tail:\n" + text[-2500:])
    states = sandbox_states(text)
    check(None not in states, f"sandbox: the four camera lines ({states})")
    if None not in states:
        check_positions(check, "sandbox", *states)
    want = "[CHAT] " + LINE.format(name=name)
    check(want in text, f"sandbox: the chat says '{want[7:]}'")
    if want not in text:
        print("\n".join(l for l in text.splitlines() if "[CHAT]" in l))


def scenario_server(a, results, kind="rust"):
    """The client against a server: `mc_serve` (`kind` rust) or the integrated server of the client itself (`integrated`: the cheats world
    makes the owner an operator, the console is the client's stdin)."""
    name = "McTpMp" if kind == "rust" else "McTpSp"
    label = "server" if kind == "rust" else kind
    a = argparse.Namespace(**{**vars(a), "server": kind})
    run = m.Run(a)
    check = lambda c, w: (print(("ok      " if c else "FAILED  ") + w), results.append(c))
    try:
        run.begin("tpfar")
        # (the cheats: `/tp` needs level 2)
        cl = run.spawn(name, "|".join(tp_steps(name, "dump")), "client.log")
        m.wait_login(run, name)
        if kind == "rust":
            run.server.proc.send(f"op {name}")
        text = run.finish(cl, timeout=HARD_TIMEOUT)
        d = m.dumps(text)
        have = {"before", "t3", "t13", "late"} <= set(d)
        check(have, f"{label}: the client printed its dumps ({sorted(d)})")
        if have:
            # (the dump's pos is the eye: feet = y - 1.62)
            check_positions(check, label, *(d[k]["pos"] for k in ("before", "t3", "t13", "late")), yoff=1.62)
        want = "[CHAT] " + LINE.format(name=name)
        check(want in text, f"{label}: the chat says '{want[7:]}'")
        if want not in text:
            print("\n".join(l for l in text.splitlines() if "[CHAT]" in l))
    except m.Abort as e:
        check(False, f"server: HARNESS ABORT: {e}")
    finally:
        tail = run.server.proc.text()[-1500:] if run.server else ""
        run.end()
        if results and not results[-1]:
            print("server log tail:\n" + tail)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--only", default=None)
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--server", default="rust")
    a = ap.parse_args()
    if not a.no_build:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "mc-server"], cwd=ROOT, env=env, check=True)
    a.no_build = True
    names = a.only.split(",") if a.only else ["integrated", "sandbox", "server"]
    results = []
    for n in names:
        print(f"--- {n}")
        {"sandbox": scenario_sandbox, "server": scenario_server, "integrated": lambda a, r: scenario_server(a, r, "integrated")}[n](a, results)
    bad = results.count(False)
    if bad:
        print(f"\n{bad} checks FAILED")
        return 1
    print("tp far: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
