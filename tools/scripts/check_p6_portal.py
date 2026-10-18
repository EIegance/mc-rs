"""P6-9 / P6-10: a nether portal in creative mode, live (the Rust client on its integrated server; the world of `check_d210.py watch`).

    python -I tools/scripts/check_p6_portal.py [--no-build] [--mode 1|0]

The player (survival or creative by the console's `gamemode`) lights the portal with flint and steel, walks in (9 ticks of the forward key) and
the `state` lines every 2 ticks say when the client's world became the Nether's (`dim -1`). Creative: `PlayerEntity.getMaxNetherPortalTime()`
is 0, so the first tick in the portal block changes the dimension; a survivor stands in it for 80 ticks.
Output: run/d210-check/p6-portal-<mode>/client.log
"""
import argparse
import os
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_multiplayer_net as m  # noqa: E402
import setup_reference as s  # noqa: E402
import testpar  # noqa: E402

NAME = "McP6"
m.WORLD_OF.update({"p6-portal": "d210portal"})


def run_once(mode, server):
    a = argparse.Namespace(server=server, seed=3, no_build=True)
    run = m.Run(a)
    try:
        run.begin("p6-portal")
        steps = ["wait:60", "stand:263.5,238.5", "wait:10", "slotitem:259", "lookat:263.5,70.0,236.5", "wait:5", "use", "wait:20", "state:lit", "keys:f,9"]
        for i in range(60):
            steps += ["wait:1", f"state:p{i:02d}"]
        steps += ["quit"]
        cl = run.spawn(NAME, "|".join(steps), "client.log")
        m.wait_login(run, NAME)
        run.give(NAME, [(259, "1")])
        if mode == 1:
            run.server.proc.send(f"gamemode 1 {NAME}")
        text = run.finish(cl, timeout=240)
    except m.Abort as e:
        print(f"HARNESS ABORT: {e}")
        return None
    finally:
        run.end()
    rows = re.findall(r"\[client\] state (?:pos ([-\d.]+) ([-\d.]+) ([-\d.]+) .*?dim (-?\d+) health ([\d.]+).*?creative (\w+))", text)
    states = [(i, r[3], r[5]) for i, r in enumerate(rows)]
    dims = [d for _, d, _ in states]
    first = next((i for i, d in enumerate(dims) if d == "-1"), None)
    creative = [c for _, _, c in states][-1:]
    print(f"mode {mode}: dims per state line {dims}")
    print(f"mode {mode}: the first line in the Nether: {first} (creative flag of the client: {creative})")
    return first, text


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--mode", type=int, default=None)
    ap.add_argument("--server", default="integrated", choices=("integrated", "rust"))
    a = ap.parse_args()
    if not a.no_build:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "mc-server"], cwd=s.ROOT, env=env, check=True)
    modes = [a.mode] if a.mode is not None else [1, 0]
    ok = True
    for mode in modes:
        r = run_once(mode, a.server)
        if r is None or r[0] is None:
            ok = False
            continue
        first = r[0]
        # (the lit / state lines: index 0 is "lit", then one per tick (and the walk takes 9 ticks): creative arrives within ~20 lines,
        # a survivor needs the 80 ticks of the counter)
        if mode == 1 and first > 25:
            print("FAILED: creative did not change dimension at once")
            ok = False
        if mode == 0 and first < 20:
            print("FAILED: a survivor changed dimension early")
            ok = False
    print("P6 PORTAL OK" if ok else "P6 PORTAL FAILED")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
