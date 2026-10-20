"""P8-7 (playtest, 2026-10-20): the own player did not render burning (first person overlay, F5 flames) on the Rust client. Vanilla: the
server sets bit 0 of the synced flags (data 0) of a burning entity and sends it to the player too (packet 40); the client's own timer is 0
(`Entity.baseTick`: `world.isMultiplayer`), so `Entity.isOnFire()` = the synced flag: `ItemInHandRenderer.renderScreenEffects` draws the fire
overlay and `Render.doRenderShadowAndFire` the flames on the own body in F5.

A live client against our `mc_serve` (or `--server integrated`: the client's own integrated server), world `mp_net`: the client places
fire with a flint and steel, walks into it and out again; the checks read the client's `state` line (`burning <bool>`, `Entity.isOnFire()`
of its own body): not burning before, burning in the fire and after leaving it (the 8 seconds the server's timer runs), not burning once
the fire is out. A shot of the burning view is kept.

Run: python -I tools/scripts/check_p8_7_fire.py [--no-build] [--server rust|integrated] [--view 0|1]
"""
import argparse
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools" / "scripts"))
import check_multiplayer_net as m  # noqa: E402
import testpar  # noqa: E402

SHOTS = Path(os.environ.get("TEMP", "/tmp"))
FLINT = 259


class QuietServer(m.RustServer):
    """`mc_serve --no-monsters`: nothing hunts the scripted player (a monster near the bed would refuse the sleep)."""

    def start(self):
        shutil.copytree(self.world_src, self.work / "world")
        self.proc = m.Proc([str(self.exe), "--world", str(self.work / "world"), "--port", str(self.port), "--seed", str(self.seed),
                            "--view", "4", "--spawn-protection", "0", "--no-monsters"], self.work / "server.log", stdin=True)


def states_of(text):
    """[(burning, health)] of the `[client] state ...` lines in order."""
    return [(m_.group(2) == "true", float(m_.group(1))) for m_ in re.finditer(r"\[client\] state .* health ([\d.]+) .* burning (\w+)", text)]


def scenario_fire(run, view):
    name = "McBurn"
    shot = lambda tag: f"shot:{(SHOTS / f'fire-{tag}.png').as_posix()}"
    # the floor's top is y 4: the fire goes on the block at (252, 3, 251), the click on its top face; the player then walks into it
    steps = ["untilitem:36", "wait:10", "slotitem:259", "state",
             "lookat:252.5,4.0,251.5", "wait:6", "use", "wait:10", "state",       # the fire is ahead: not burning yet
             "stand:252.5,251.5", "wait:30", "state", shot("in"),                   # in the fire: burning
             "stand:252.5,248.5", "wait:20", "state", shot("out"),                  # out of it: still burning (the timer of 8 s)
             "wait:400", "state", "quit"]                                           # all out: not burning
    if view:
        steps[2:2] = ["key:63", "unkey:63", "wait:3"] * view  # F5 (LWJGL 63): the perspective
    a = m.start_player_at(run, name, (252.5, 250.5), steps, "fire.log", gives=[])
    run.server.proc.send(f"give {name} {FLINT} 1")
    text = run.finish(a, timeout=300)
    st = states_of(text)
    print("fire: (burning, health) per state line:", st)
    run.check(len(st) >= 5, f"fire: the client printed its states ({len(st)})")
    if len(st) < 5:
        print(text[-3000:])
        return
    before, placed, inside, outside, later = st[:5]
    run.check(not before[0] and not placed[0], f"fire: not burning before walking in {before} {placed}")
    run.check(inside[0], f"fire: burning in the fire {inside}")
    run.check(outside[0], f"fire: still burning right after leaving it {outside}")
    run.check(not later[0], f"fire: not burning when it is out {later}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--seed", type=int, default=3)
    ap.add_argument("--server", choices=("rust", "integrated"), default="rust", help="mc_serve, or the client's own integrated server")
    ap.add_argument("--mode", choices=("survival", "creative"), default="survival")
    ap.add_argument("--view", type=int, default=0, help="the perspective of the run (not scripted yet: 0)")
    a = ap.parse_args()
    if not a.no_build:
        env = testpar.cargo_env()
        subprocess.run([testpar.cargo_exe(env), "build", "--release", "-p", "client", "-p", "mc-server"], cwd=ROOT, env=env, check=True)
    a.no_build = True
    if a.server == "rust":
        m.RustServer = QuietServer
    run = m.Run(a)
    print("--- fire")
    run.begin("fire")
    try:
        scenario_fire(run, a.view)
    except m.Abort as e:
        run.check(False, f"bed: HARNESS ABORT: {e}")
    finally:
        tail = run.server.proc.text()[-2500:] if run.server else ""
        run.end()
    bad = [w for ok, w in run.results if not ok]
    if bad:
        print(f"\n{len(bad)} checks FAILED\nserver log (tail):\n" + tail)
        return 1
    print("P8-7 fire client checks passed")
    return 0


if __name__ == "__main__":
    sys.exit(main())
