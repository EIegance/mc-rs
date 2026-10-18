"""P6-10: entering the End by its portal, live (the Rust client against `mc_serve` or its integrated server; the world of
`check_multiplayer_net.py remote_end`: a completed end portal east of the spawn, a gap in the ring to walk in by).

    python -I tools/scripts/check_p6_end.py [--no-build] [--mode 0|1] [--server integrated|rust]

After the portal the client prints the block under the platform (`block:100,48,0`: obsidian 49), a state and a screenshot. `mode` 1 makes the
player creative first: a creative player is put at the packet's overworld coordinates inside the End (the original's `handlePlayerMove`, D238).
Output: the lines and `run/multiplayer-net-*/p6-end/end-<mode>.png`.
"""
import argparse
import re
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_multiplayer_net as m  # noqa: E402
import setup_reference as s  # noqa: E402
import testpar  # noqa: E402

NAME = "McP6e"
m.WORLD_OF.update({"p6-end": "mp_end"})


def run_once(mode, server, ticks):
    a = argparse.Namespace(server=server, seed=3, no_build=True)
    run = m.Run(a)
    shot = (Path("p6-end-%d.png" % mode)).as_posix()
    try:
        run.begin("p6-end")
        shot = (run.work / f"end-{mode}.png").as_posix()
        steps = ["untilitem:36", "wait:5", "stand:254.5,253.5", "stand:254.5,263.5", "look:-90,0", "keys:f,17", "untildim:1"]
        for t in (2, 10, 40, 100):
            steps += [f"wait:{t}", f"state:t{t}", "block:100,48,0", "block:100,40,0", "block:107,48,3"]
        steps += [f"shot:{shot}", "wait:3", "quit"]
        cl = run.spawn(NAME, "|".join(steps), "end.log")
        m.wait_login(run, NAME)
        import time
        time.sleep(1.0)
        run.give(NAME, [(20, 64)])
        if mode == 1:
            run.server.proc.send(f"gamemode 1 {NAME}")
        text = run.finish(cl, timeout=300)
    except m.Abort as e:
        print(f"HARNESS ABORT: {e}")
        return None
    finally:
        run.end()
    print("\n".join(l[:260] for l in text.splitlines() if "[client] state" in l or "[client] block" in l))
    return text


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--mode", type=int, default=None)
    ap.add_argument("--server", default="integrated", choices=("integrated", "rust"))
    a = ap.parse_args()
    if not a.no_build:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "mc-server"], cwd=s.ROOT, env=env, check=True)
    ok = True
    for mode in [a.mode] if a.mode is not None else [0, 1]:
        print(f"--- mode {mode} ({a.server})")
        text = run_once(mode, a.server, 0)
        if text is None:
            ok = False
            continue
        blocks = re.findall(r"\[client\] block 100,48,0: (\d+)", text)
        print(f"mode {mode}: the obsidian under the platform, as the client's world holds it over time: {blocks}")
        if not blocks or blocks[-1] != "49":
            ok = False
    print("P6 END OK" if ok else "P6 END FAILED")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
