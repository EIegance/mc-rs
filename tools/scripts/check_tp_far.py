"""`/tp` far away (slice U1): the player and the camera are at the target at once, the world loads around them, and the chat line says
where to (`commands.tp.success.coordinates` = `Teleported %s to %.2f,%.2f,%.2f`, which the client's language loader turns into
`%s,%s,%s`: the Doubles come out as `Double.toString`, e.g. `20000.5,80.0,-20000.5`).

Two runs of the Rust client, each against a world with commands allowed (`tools/screens/build_world.py mp_net`: a stone floor around the
spawn, the rest generated):
  integrated  the single-player world on the integrated server (`--integrated DIR`, the default way to play): `/tp NAME 20000.5 80 -20000.5`
              typed as a chat line (the cheats world makes the owner an operator)
  server      the client against our `mc_serve` bound to 127.0.0.1 (the player is made an operator on the console first)
Neither run gets any input after the chat line: the `state` / `dump` steps only read. The camera (the `pos` of both) must be at the target
within 3 ticks of the command, the chat must have the exact line, and some ticks later the body must have fallen (it ticks: the chunk it
stands in was loaded around the new camera; a body that waits for a chunk nobody loads stays at its y for good).

Run: python -I tools/scripts/check_tp_far.py [--only integrated,server] [--no-build]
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


def check_positions(run_check, label, before, t3, t13, late, yoff=0.0):
    near = lambda p: abs(p[0] - TARGET[0]) < 0.01 and abs(p[2] - TARGET[2]) < 0.01
    run_check(not near(before), f"{label}: the player starts away from the target ({before})")
    run_check(near(t3), f"{label}: the camera is at the target 3 ticks after the command, no input ({t3})")
    run_check(near(t13), f"{label}: ... and 13 ticks after ({t13})")
    run_check(late is not None and near(late) and late[1] - yoff < TARGET[1] - 1.0, f"{label}: the world loaded around the player and its body ticked: it fell from y {TARGET[1]} ({late})")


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
    names = a.only.split(",") if a.only else ["integrated", "server"]
    results = []
    for n in names:
        print(f"--- {n}")
        {"server": scenario_server, "integrated": lambda a, r: scenario_server(a, r, "integrated")}[n](a, results)
    bad = results.count(False)
    if bad:
        print(f"\n{bad} checks FAILED")
        return 1
    print("tp far: all checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
