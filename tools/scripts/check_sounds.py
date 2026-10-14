"""The sounds of the Rust client in a server game (D213), against our `mc_serve` or Mojang's ORIGINAL 1.6.4 server.

One player (the actor) walks to the standing spot of the `mp_net` world and does things (places and breaks blocks, eats, draws a bow,
opens a door, ...); a second client (the listener) stands at the spawn. Both run with `MC_SOUND=null MC_SOUND_LOG=1`, and the
`[sound]` lines they print are read: what a sound is called, how loud, how high (up to the draws of the random pitch), and where.
The same script on both servers must give the same sound names in the same order for what the server decides (packets 61 / 62), and the
client-side sounds (steps, eating, the GUI) come from the client alone; `--server original` is the reference.

Run: python -I tools/scripts/check_sounds.py [--server rust|original] [--only own,...] [--no-build]
Output: run/sounds[-original]/<scenario>/{server.log, actor.log, listener.log}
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
import check_multiplayer_net as net  # noqa: E402
import testpar  # noqa: E402
from check_multiplayer import OriginalServer, RustServer  # noqa: E402

ENV = {"MC_SOUND": "null", "MC_SOUND_LOG": "1", "MC_BG_FPS": "30"}


class Run(net.Run):
    def __init__(self, a):
        super().__init__(a)
        self.base = ROOT / "run" / ("sounds" if a.server == "rust" else "sounds-original")
        shutil.rmtree(self.base, ignore_errors=True)
        self.base.mkdir(parents=True)

    def spawn(self, name, script, log, game="game-a", env=None):
        return super().spawn(name, script, log, game=game, env={**ENV, **(env or {})})


def sound_lines(text):
    return net.sounds_of(text)


def show(title, sounds, limit=80):
    print(f"  {title}: {len(sounds)} sounds")
    for s in sounds[:limit]:
        where = "" if s[3] is None else f" at ({s[3][0]:.1f}, {s[3][1]:.1f}, {s[3][2]:.1f})"
        print(f"    {s[0]} volume={s[1]:.3f} pitch={s[2]:.3f}{where}")


def names(sounds):
    return [s[0] for s in sounds]


def scenario_own(run):
    """What the player hears of what it does itself: places a block, eats a golden apple (the button held), opens and closes a door,
    throws a snowball, draws a bow and shoots it, and falls (the console's `tp` puts the player up). The items are found by id
    (the original server's `give` throws them and they are picked up in any order)."""
    steps = ["untilitem:41", "wait:10",
             # place cobblestone on the floor ahead
             "slotitem:4", "lookat:273.5,4.0,262.5", "wait:8", "use", "wait:20",
             # eat (golden apple: always edible): the button is held for 45 ticks
             "slotitem:322", "look:0,0", "wait:4", "rightdown", "wait:45", "rightup", "wait:10",
             # a door placed on the floor and opened
             "slotitem:324", "lookat:273.5,4.0,262.5", "wait:8", "use", "wait:10", "lookat:273.5,4.5,262.5", "wait:8", "use", "wait:15", "use", "wait:15",
             # a snowball, then a bow drawn for 25 ticks
             "slotitem:332", "look:0,0", "wait:4", "use", "wait:20",
             "slotitem:261", "look:0,0", "wait:4", "rightdown", "wait:25", "rightup", "wait:20",
             # the fall
             "dump:fall", "wait:100", "dump:hurt", "wait:20",
             "quit"]
    actor = "McActor"
    a = net.start_player(run, actor, steps, "actor.log", gives=[(4, 16), (322, 2), (324, 1), (332, 4), (261, 1), (262, 16)])
    if not a.wait_for("dump fall", 120):
        raise net.Abort("the actor did not reach the fall")
    time.sleep(0.5)
    run.server.proc.send(f"tp {actor} 273.5 12.5 262.5")
    ta = run.finish(a, timeout=200)
    sa = sound_lines(ta)
    show("actor", sa)
    return sa


def scenario_cart(run):
    """The rolling of a minecart: four rails in a row, a minecart on the first, the player mounts it and pushes (packet 27) for a while."""
    steps = ["untilitem:37", "wait:10", "slotitem:66"]
    # the row z = 264.5 is free between the enchanting table (274.5) and the brewing stand (270.5)
    for x in (272.5, 273.5, 271.5):
        steps += [f"lookat:{x},4.0,264.5", "wait:8", "use", "wait:10"]
    steps += ["slotitem:328", "lookat:272.5,4.05,264.5", "wait:8", "use", "wait:15",
              "untilentity:minecart", "wait:10", "lookat:272.5,4.4,264.5", "wait:8", "use", "untilride", "wait:10",
              "keys:f,80", "wait:30", "keys:s,6", "untilnoride", "wait:40", "quit"]
    a = net.start_player(run, "McRider", steps, "actor.log", gives=[(66, 4), (328, 1)])
    ta = run.finish(a, timeout=200)
    sa = sound_lines(ta)
    show("actor", [s for s in sa if s[0].startswith("minecart") or s[0].startswith("dig.") or s[0].startswith("random.")])
    return sa


SCENARIOS = {"own": scenario_own, "cart": scenario_cart}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--server", choices=("rust", "original"), default="rust")
    ap.add_argument("--only", default=None)
    ap.add_argument("--no-build", action="store_true")
    ap.add_argument("--seed", type=int, default=3)
    a = ap.parse_args()
    if not a.no_build:
        env = testpar.cargo_env()
        pk = ["-p", "client"] + (["-p", "mc-server"] if a.server == "rust" else [])
        subprocess.run([testpar.cargo_exe(env), "build", "--release", *pk], cwd=ROOT, env=env, check=True)
    run = Run(a)
    for name in (a.only.split(",") if a.only else SCENARIOS):
        print(f"--- {name} ({a.server} server)")
        run.begin(name)
        try:
            SCENARIOS[name](run)
        except net.Abort as e:
            print(f"HARNESS ABORT: {e}")
        finally:
            run.end()
    return 0


if __name__ == "__main__":
    sys.exit(main())
